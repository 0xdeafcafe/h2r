//! The stage texture commits `0x0001cf50` and `0x0001cf80` in Rust
//! (docs/rewrites/engine/render-loop.md, "One frame"), for every caller outside
//! the cut frame. The flares' pass setup `0x0002dd30` and draw pass
//! `0x0002df00` that also made them are cut with the guest render loop
//! (`crate::one_frame`).
//!
//! No guest body that reaches the device runs. A commit this cannot make
//! panics, named `stage_textures: <cause>`. Counted `stage_textures_calls`.

use guest_layout::memory::GuestMemory;

use crate::native_targets::{self, Arm, Host, STAGE_COMMITTED, STAGE_REQUESTED, unhandled};
use crate::pass_setup::{device, put, word};

pub static STAGE_TEXTURES: Arm = Arm::new("stage_textures");

type Cause = &'static str;

/// `0x0001cf50` (`changed`: each stage whose request differs from its
/// commit) or `0x0001cf80` (every stage): the stage's texture set to its
/// request, the commit updated.
pub fn commit_textures(
    mem: &mut dyn GuestMemory,
    host: &dyn Host,
    changed: bool,
) -> Result<(), Cause> {
    for stage in 0..4 {
        let requested = word(mem, STAGE_REQUESTED + 4 * stage)?;
        if changed && word(mem, STAGE_COMMITTED + 4 * stage)? == requested {
            continue;
        }
        device(host.texture(mem, stage, requested))?;
        put(mem, STAGE_COMMITTED + 4 * stage, requested)?;
    }
    Ok(())
}

fn textures_call(
    changed: bool,
) -> impl Fn(
    &mut runtime::CpuAbi,
    &mut runtime::ExecCtx,
    u32,
) -> Result<runtime::TransferAbi, runtime::GuestFault>
+ Send
+ Sync
+ 'static {
    move |cpu, ctx, _addr| {
        STAGE_TEXTURES.call();
        let host = native_targets::installed("stage_textures");
        let rt = std::sync::Arc::clone(ctx.runtime());
        {
            let mut mem = rt.memory();
            commit_textures(&mut *mem, &*host, changed)
                .unwrap_or_else(|cause| unhandled("stage_textures", cause));
        }
        ctx.memory().ret(cpu, 0)
    }
}

/// The counters `render.scene` reports.
pub fn counters() -> Vec<(String, u64)> {
    STAGE_TEXTURES.counters()
}

/// Places the two commits' implementations (`native_targets`' build).
pub fn place(b: &mut hooks::Builder<'_>) {
    use guest_layout::points;
    b.raw()
        .implement(
            &points::STAGE_TEXTURES_COMMIT,
            "native_stage_textures_commit",
            textures_call(true),
        )
        .context_only().replaces_guest();
    b.raw()
        .implement(
            &points::STAGE_TEXTURES_REBIND,
            "native_stage_textures_rebind",
            textures_call(false),
        )
        .context_only().replaces_guest();
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use guest_layout::memory::FlatMemory;

    use super::*;
    use crate::native_targets::Bind;

    #[derive(Default)]
    struct Device {
        textures: Mutex<Vec<(u32, u32)>>,
    }

    impl Host for Device {
        fn bind(&self, _: &mut dyn GuestMemory, _: Bind, _: u32, _: u32) -> bool {
            true
        }
        fn clear(&self, _: &mut dyn GuestMemory, _: u32, _: u32, _: u32, _: u32) -> bool {
            true
        }
        fn bound(&self) -> Option<[u32; 8]> {
            Some([0; 8])
        }
        fn texture(&self, _: &mut dyn GuestMemory, stage: u32, texture: u32) -> bool {
            self.textures.lock().unwrap().push((stage, texture));
            true
        }
        fn pixel_shader(&self, _: &mut dyn GuestMemory, _: u32) -> bool {
            true
        }
        fn render_state(&self, _: &mut dyn GuestMemory, _: u32, _: u32) -> bool {
            true
        }
        fn simple_state(&self, _: &mut dyn GuestMemory, _: u32, _: u32) -> bool {
            true
        }
    }

    fn mem() -> FlatMemory {
        FlatMemory::new(0x0040_0000, 0x0030_0000)
    }

    #[test]
    fn the_changed_commit_sets_only_stages_that_differ() {
        let (mut m, d) = (mem(), Device::default());
        m.set_u32(STAGE_REQUESTED + 4, 0x10).unwrap();
        m.set_u32(STAGE_REQUESTED + 8, 0x20).unwrap();
        m.set_u32(STAGE_COMMITTED + 8, 0x20).unwrap();
        commit_textures(&mut m, &d, true).unwrap();
        assert_eq!(*d.textures.lock().unwrap(), vec![(1, 0x10)]);
        assert_eq!(m.u32(STAGE_COMMITTED + 4).unwrap(), 0x10);
        commit_textures(&mut m, &d, false).unwrap();
        assert_eq!(
            d.textures.lock().unwrap().len(),
            5,
            "the rebind sets all four"
        );
    }
}
