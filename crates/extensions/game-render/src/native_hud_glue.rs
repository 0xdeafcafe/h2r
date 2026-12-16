//! The game's UI callbacks' host (`render_bridge::native_hud`). The Rust
//! HUD draws its quads, widgets and strings from their shaders' Rust
//! materials (`crate::hud_native`), and the menus' runs, model views,
//! skull widgets, the modal blur and the motion sensor (its offscreen
//! target and composite, `render_bridge::native_hud::sensor::overlay`)
//! are stages placed on the overlay. A
//! draw the guest itself would issue (a captured fan, bar or outline) has
//! no device behind it and panics by name.

use std::sync::Arc;

use guest_layout::memory::GuestMemory;
use render_bridge::native_hud::{Host, HudTagQuad, HudVertices, UiScope};

struct Glue;

/// A guest UI draw with no typed stage.
fn guest(what: &str) -> ! {
    unimplemented!("hud: the guest's {what} from the device")
}

/// Multiplayer uses the second interface where a biped has one.
fn biped_hud(mem: &dyn GuestMemory, definition: u32) -> Option<u32> {
    use crate::hud_swap::{HUD_INTERFACE_LEN, UNIT_HUD_INTERFACES};

    let interfaces = definition.checked_add(UNIT_HUD_INTERFACES)?;
    let slot = mem.u32(interfaces).ok()?.checked_sub(1)?.min(1);
    let list = mem.u32(interfaces.checked_add(4)?).ok().filter(|&at| at != 0)?;
    let datum = mem.u32(list.checked_add(slot * HUD_INTERFACE_LEN + 4)?).ok()?;
    (datum != u32::MAX).then_some(datum)
}

impl Host for Glue {
    fn weapon_hud(&self, user: u32) -> Option<render_bridge::native_hud::definitions::WeaponHud> {
        let (source, definition, remaining) = game_core::hud::pogo_battery(user)?;
        Some(render_bridge::native_hud::definitions::WeaponHud { source, definition, remaining })
    }

    fn hud_unit_definition(&self, mem: &dyn GuestMemory, user: u32) -> Option<u32> {
        use guest_layout::{
            handle::DatumHandle,
            tags::{self, GroupTag},
            view::objects,
        };

        if user != crate::forge_view::USER {
            return None;
        }
        let unit = sim_state::local_player(mem, user).ok()??.unit(mem).ok()?.get()?;
        let biped = DatumHandle::from_raw(crate::forge_view::hud_biped(unit)?)?;
        let (_, object) = objects::get(mem, biped).ok()??;
        let definition = tags::tag_get_checked(
            mem,
            object.definition(mem).ok()??,
            GroupTag(u32::from_be_bytes(*b"bipd")),
        )
        .ok()??;
        biped_hud(mem, definition)
    }

    fn rust_hud_quad(&self, mem: &mut dyn GuestMemory, at: &HudTagQuad, vertices: &HudVertices) -> bool {
        crate::hud_native::draw(mem, at, vertices)
    }

    fn rust_hud_widget(&self, mem: &mut dyn GuestMemory, widget: &render_bridge::native_hud::WalkWidget) -> bool {
        crate::hud_native::draw_widget(mem, widget)
    }

    fn rust_hud_text(&self, mem: &mut dyn GuestMemory, text: &render_bridge::native_hud::WalkText) -> bool {
        crate::hud_native::draw_text(mem, text)
    }

    fn rust_string(&self, mem: &mut dyn GuestMemory, run: &render_bridge::native_hud::strings::StringRun) -> bool {
        crate::hud_native::draw_string(mem, run)
    }

    fn draw_quad(&self, _: &mut dyn GuestMemory, _: &HudVertices) -> bool {
        guest("screen quad")
    }

    fn motion_sensor(&self, mem: &mut dyn GuestMemory, draw: &render_bridge::native_hud::sensor::Draw) -> bool {
        // The editing camera has no player radar. Keep other seats intact.
        if crate::forge_view::hide_tracker(draw.user) {
            return true;
        }
        let overlay = render_bridge::native_hud::sensor::overlay(&*mem, draw)
            .unwrap_or_else(|why| unimplemented!("hud: the motion sensor does not draw ({why})"));
        if !crate::hud_overlay::place_hud(mem, overlay) {
            unimplemented!("hud: the motion sensor is not placed (no map art, or a bitmap did not decode)");
        }
        true
    }

    fn hud_piece(&self, mem: &mut dyn GuestMemory, piece: frame_scene::Overlay) -> bool {
        // Flat cells: no map art to decode.
        crate::hud_overlay::place_hud(mem, piece)
    }

    fn inline_ui_quad(&self, _: &mut dyn GuestMemory, primitive: u32, _: Vec<u8>) -> bool {
        guest(&format!("inline bar (primitive {primitive})"))
    }

    fn replace_widget(&self, mem: &mut dyn GuestMemory, widget: u32) -> bool {
        game_core::hires::lobby::omit_map_line(mem, widget)
            || crate::skulls_model::gpu::replace_widget(mem, widget)
    }

    fn model_view(&self, mem: &mut dyn GuestMemory, bounds: [u16; 4], view: &frame_scene::OverlayModelView) {
        crate::forge_view::appearance_view(mem, bounds, view);
    }

    fn ui_overlay(&self, _: &mut dyn GuestMemory) -> Option<bool> {
        Some(true)
    }

    fn ui_text(&self, mem: &dyn GuestMemory) -> Option<Box<dyn render_bridge::native_hud::ui_overlay::UiText>> {
        Some(Box::new(crate::hud_overlay::menu_text::MenuText {
            fonts: crate::hud_overlay::fonts()?,
            sprites: crate::hud_overlay::map_glyphs::current(mem),
        }))
    }

    fn ui_custom_widget(&self, mem: &dyn GuestMemory, widget: u32) -> bool {
        game_core::hires::lobby::omit_map_line(mem, widget)
            || crate::skulls_model::gpu::custom_widget(mem, widget)
    }

    fn ui_bitmap(&self, mem: &dyn GuestMemory, widget: u32, part: &mut frame_scene::Overlay) {
        use game_core::hires::lobby;

        if !lobby::incursion(mem, widget) {
            return;
        }
        if lobby::picture().is_none() {
            part.items.clear();
            return;
        }
        let (tag, image) = lobby::KEY;
        for item in &mut part.items {
            item.material.texture = frame_scene::OverlayTexture::Bitmap { tag, image };
        }
    }

    fn replaces_menu(&self) -> bool {
        crate::hud_overlay::forge::covers_menu()
    }

    fn ui_pass(&self, mem: &mut dyn GuestMemory, part: &Arc<frame_scene::Overlay>) -> bool {
        crate::hud_overlay::place_menu(mem, part)
    }

    fn modal_blur(&self, mem: &mut dyn GuestMemory, call: &render_bridge::native_hud::modal_blur::ModalBlur) -> bool {
        crate::modal_blur_glue::arm(mem, call)
    }

    fn finish_modal_blur(&self, mem: &mut dyn GuestMemory, esp: u32) -> bool {
        crate::modal_blur_glue::finish(mem, esp)
    }

    fn enter_ui(&self, _: &mut dyn GuestMemory, _: UiScope, _: u32, _: bool) {}

    fn leave_ui(&self, _: &mut dyn GuestMemory, _: UiScope, _: u32) {}
}

pub fn install() {
    render_bridge::native_hud::set_host(Arc::new(Glue));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forge_uses_the_parked_bipeds_multiplayer_hud_interface() {
        let mut mem = guest_layout::testing::FakeGuest::new();
        let biped = 0x6000;
        let interfaces = biped + crate::hud_swap::UNIT_HUD_INTERFACES;
        let list = 0x7000;
        mem.put_u32(interfaces, 0).put_u32(interfaces + 4, list);
        assert_eq!(biped_hud(&mem, biped), None);

        mem.put_u32(interfaces, 1).put_u32(list + 4, 0x1234_0001);
        assert_eq!(biped_hud(&mem, biped), Some(0x1234_0001));

        mem.put_u32(interfaces, 2).put_u32(list + 12, 0x1234_0002);
        assert_eq!(biped_hud(&mem, biped), Some(0x1234_0002));
    }
}
