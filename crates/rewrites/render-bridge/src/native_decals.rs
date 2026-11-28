//! `native-decals`: the dynamic decals drawn from the scene
//! (docs/graphics/retire-d3d-decals.md).
//!
//! The decal callback `0x00044040` returns without its body: its records
//! are already in the frame's scene (`scene_extract::decals`, extracted at
//! the view's layer 3), so nothing in the callback is read. At each call
//! of the mode wrapper's caller `0x0002c370` (`points::RENDER_DECAL_MODE`,
//! EAX the mode) the installed [`Host`] draws the open view's decals of
//! that mode from the scene's groups (`native_render::decal_scene`). With
//! no host installed the callback has nothing to return to and the
//! scene's decals are undrawn: a named gap, not the guest's draw.

use std::sync::{Arc, Mutex};

use guest_layout::memory::GuestMemory;
use guest_layout::points;
use native_render::decal::Mode;

use hooks::{BuildError, Builder, Feature, Manifest};

pub const ID: &str = "native-decals";

pub fn on(_: &hooks::Switches) -> bool {
    true
}

/// What draws the open view's decals of a mode: the game's glue over the
/// device.
pub trait Host: Send + Sync {
    /// The mode wrapper's call for `mode`: pushes the open view's decals
    /// of that mode (`scene_step::with_open`, `decal_scene::groups`) as
    /// frame ops.
    fn mode(&self, mem: &dyn GuestMemory, mode: Mode);
}

static HOST: Mutex<Option<Arc<dyn Host>>> = Mutex::new(None);

/// Installs the host (boot).
pub fn set_host(host: Arc<dyn Host>) {
    *HOST.lock().unwrap_or_else(|e| e.into_inner()) = Some(host);
}

fn host() -> Option<Arc<dyn Host>> {
    HOST.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

pub struct NativeDecals;

impl Feature for NativeDecals {
    fn manifest(&self) -> Manifest {
        Manifest::new(ID, "Dynamic decals drawn by the native GPU renderer from the scene")
            .doc("docs/graphics/native-decals-research.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        if !on(b.switches()) {
            return Ok(());
        }
        // One call per mode of a view (`0x0002c370`, EAX the mode): the
        // mode's decals from the scene.
        b.raw()
            .observe_before(&points::RENDER_DECAL_MODE, "native_decals_begin", |o| {
                let Some(mode) = Mode::from_guest(o.cpu.eax as i16) else {
                    return;
                };
                if let Some(host) = host() {
                    let g = o.guest();
                    host.mode(&*g, mode);
                }
            })
            .context_only();
        // The callback returns without its body, the one per visible
        // cluster the mode's list names: its records are the scene's.
        b.raw()
            .implement(&points::DECAL_RENDER, "native_decals_cut", |cpu, ctx, addr| {
                if addr == points::DECAL_RENDER.base {
                    let rt = Arc::clone(ctx.runtime());
                    let mut g = rt.memory();
                    return g.ret(cpu, 8);
                }
                original(cpu, ctx, addr)
            })
            .context_only();
        b.snapshot(hooks::SnapshotPolicy::Stateless);
        Ok(())
    }
}

/// The original body at `addr`.
fn original(cpu: &mut runtime::CpuAbi, ctx: &mut runtime::ExecCtx, addr: u32) -> Result<runtime::TransferAbi, runtime::GuestFault> {
    if let Some(original) = ctx.runtime().resolve_original(addr) {
        return Ok(original.invoke(cpu, ctx, addr));
    }
    let event = ctx.emit(runtime::Event::UnsupportedTarget {
        pc: cpu.eip,
        target: addr,
        kind: runtime::abi::JUMP,
        route: runtime::abi::ENTRY,
    });
    Ok(runtime::TransferAbi::fault(event))
}
