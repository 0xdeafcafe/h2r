//! The Halo 1 static HUD panels' tint and flash colours in Halo 2's widget
//! combiner: the colour seam of the Rust HUD walk
//! (docs/engine/native-render/ui/native-hud-overlay.md, "The override seam"). The widget's
//! quads draw with these as the combiner constants of stages 1, 2 and 4
//! (`hud_native::draw_widget`).

use hooks::Builder;

#[cfg(feature = "desktop-runtime")]
use guest_layout::memory::{GuestMemory, MemFault};
#[cfg(feature = "desktop-runtime")]
use h1_contract::hud::{COMPONENT_START, CONTROL_FLAGS};
#[cfg(feature = "desktop-runtime")]
use super::{controls::widget_control, flash, mission_hud};

#[cfg(feature = "desktop-runtime")]
fn colour(mem: &dyn GuestMemory, widget: u32, owner: Option<(u32, u32)>, rows: u32) -> Result<Option<u32>, MemFault> {
    if let Some(colour) = super::weapon::colour(mem, widget, rows, owner)? {
        return Ok(Some(colour));
    }
    let Some(tag) = mission_hud(mem)? else {
        return Ok(None);
    };
    if !super::extended(mem, tag)? {
        return Ok(None);
    }
    let Some(entry) = widget_control(mem, tag, mem.u32(widget)?)? else {
        return Ok(None);
    };
    if mem.u32(entry + 8)? == 0 {
        return Ok(None);
    }
    let role = mem.u32(entry + 4)?;
    let at = entry + 0xc;
    let flags = mem.u32(tag + CONTROL_FLAGS)?;
    if flags & (role << 1) == 0 {
        return mem.u32(at).map(Some);
    }
    let tick = mem.u32(tag + COMPONENT_START + 4 * (role.trailing_zeros() / 2))?;
    let mut record = [0; 24];
    mem.read(at, &mut record)?;
    Ok(Some(pack(flash::flash_colour(
        &record,
        Some(flash::elapsed(mem, tick)?),
    ))))
}

#[cfg(any(feature = "desktop-runtime", test))]
fn pack(argb: [f32; 4]) -> u32 {
    u32::from_be_bytes(argb.map(|v| (v * 255.0).round() as u8))
}

/// The converted widgets' colours at the Rust walk's seam.
#[cfg(feature = "desktop-runtime")]
struct TintSeam {
    rows: u32,
}

#[cfg(feature = "desktop-runtime")]
impl render_bridge::native_hud::seam::Seam for TintSeam {
    fn colour(&self, mem: &dyn GuestMemory, at: &render_bridge::native_hud::seam::At) -> Result<Option<u32>, MemFault> {
        colour(mem, at.widget, super::weapon::owner(at.player, at.weapon), self.rows)
    }
}

pub fn register(_b: &mut Builder, _rows: u32) {
    #[cfg(feature = "desktop-runtime")]
    render_bridge::native_hud::seam::register(2, "h1-tint", std::sync::Arc::new(TintSeam { rows: _rows }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn argb_packs_in_the_combiner_constants_order() {
        assert_eq!(pack([0.5, 1.0, 0.0, 0.25]), 0x80ff_0040);
    }
}
