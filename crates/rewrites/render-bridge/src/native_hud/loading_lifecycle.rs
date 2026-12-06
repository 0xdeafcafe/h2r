//! State shared by the campaign loading widget and the scene-pass draw.

#[path = "loading/widget.rs"]
mod widget;
#[path = "loading/widget_update.rs"]
mod widget_update;
use widget::request_cache;

use super::loading;
use guest_layout::entry::Ret;
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points;

/// The widget calls 0x28980 with ECX pointing to its progress float. The
/// three zeroed words are adjacent, separate from the per-draw state that
/// the widget's close callback clears.
fn start(mem: &mut dyn GuestMemory, progress: u32) -> Result<(), MemFault> {
    mem.write(0x004b_99a0, &[0; 12])?;
    mem.set_u8(loading::STARTED, 1)?;
    mem.set_u8(loading::ACTIVE, 1)?;
    mem.set_u32(loading::PROGRESS, progress)?;
    let now = loading::clock(mem)?;
    mem.set_f32(loading::START, now)?;
    mem.set_f32(0x0046_70dc, 0.0)?;
    mem.set_f32(loading::DURATION, 0.0)
}

/// The campaign widget is a frame service even when HUD draws are switched off.
pub struct CampaignLoading;

impl hooks::Feature for CampaignLoading {
    fn manifest(&self) -> hooks::Manifest {
        hooks::Manifest::new(
            "campaign-loading",
            "The campaign loading widget and cache progress draw",
        )
        .always_on()
        .presentation_only()
        .doc("docs/rewrites/native-render/ui/native-menus-overlay.md")
    }

    fn build(&self, b: &mut hooks::Builder) -> Result<(), hooks::BuildError> {
        widget::place(b);
        widget_update::place(b);
        super::loading_progress::place(b);
        place_renderer(b);
        // Widget fields, progress and clock samples all live in guest memory.
        b.snapshot(hooks::SnapshotPolicy::Stateless);
        Ok(())
    }
}

fn place_renderer(b: &mut hooks::Builder) {
    b.raw()
        .implement_async(&points::UI_LOADING_DRAW, "native_ui_loading_draw", |cx| {
            Box::pin(async move {
                // A tool's game draws no loading screen (loading_share::quiet).
                let active = !crate::loading_share::quiet() && cx.write(loading::draw)?;
                let eax = (cx.entry().eax & !0xff) | u32::from(active);
                Ok(Ret::new(eax, 0))
            })
        })
        .context_only()
        .replaces_guest();
    b.raw()
        .implement_async(
            &points::CACHE_PROGRESS_DRAW,
            "draw cache copy progress",
            |cx| {
                Box::pin(async move {
                    let progress = cx.arg(0)?;
                    if !crate::loading_share::quiet() {
                        super::strings::progress::draw(&cx, progress).await?;
                    }
                    Ok(Ret::new(0, 4))
                })
            },
        )
        .replaces_guest();
    b.raw()
        .implement_async(&points::UI_LOADING_START, "start campaign loading", |cx| {
            Box::pin(async move {
                let progress = cx.entry().ecx;
                cx.write(|m| start(m, progress))?;
                Ok(Ret::new(0, 0))
            })
        })
        .replaces_guest();
    b.raw()
        .implement_async(&points::UI_LOADING_CLOSE, "close campaign loading", |cx| {
            Box::pin(async move {
                cx.write(loading::finish)?;
                Ok(Ret::new(0, 0))
            })
        })
        .replaces_guest();
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    #[test]
    fn opening_samples_the_clock_and_leaves_the_neighbouring_words_alone() {
        let mut m = FakeGuest::new();
        m.put(0x004b_99a0, &[0xcc; 16])
            .put(loading::STARTED, &[0xcc; 24])
            .put_u32(loading::CLOCK, 0x8000)
            .put_u8(0x8000, 1)
            .put_f32(0x8004, 0.125)
            .put_u32(0x8008, 20);
        start(&mut m, 0x509334).unwrap();
        assert_eq!(m.u32(loading::STARTED).unwrap(), 0xcccc_0101);
        assert_eq!(m.u32(loading::PROGRESS).unwrap(), 0x509334);
        assert_eq!(m.u32(loading::PROGRESS + 4).unwrap(), 0xcccc_cccc);
        assert_eq!(m.f32(loading::START).unwrap(), 2.5);
        for addr in [
            0x004b_99a0,
            0x004b_99a4,
            0x004b_99a8,
            0x0046_70dc,
            loading::DURATION,
        ] {
            assert_eq!(m.u32(addr).unwrap(), 0);
        }
        assert_eq!(m.u32(0x004b_99ac).unwrap(), 0xcccc_cccc);
    }
}
