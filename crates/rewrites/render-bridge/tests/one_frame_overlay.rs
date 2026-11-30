//! The menu's, the HUD's and the fade's overlay items reach the sealed
//! frame through the one seam they all take (`native_hud::place_part`;
//! docs/rewrites/native-render/ui/native-hud-overlay.md, "The HUD draw in Rust").
#![cfg(feature = "native-render")]

use std::sync::Arc;

use frame_scene::{Combiner, Overlay, OverlayBlend, OverlayKind, OverlayTexture, Sampler, ViewSlot};
use guest_layout::memory::GuestMemory;
use guest_layout::testing::FakeGuest;
use render_bridge::native_hud::{self, Host, fade};
use render_bridge::scene_step;
use scene_extract::ui::{CANVAS, UiBitmap, push_bitmap};

/// A graph that takes every stage placed.
struct Graph;

impl Host for Graph {
    fn ui_pass(&self, _: &mut dyn GuestMemory, _: &Arc<Overlay>) -> bool {
        true
    }
}

#[test]
fn the_menu_hud_and_fade_items_reach_the_sealed_frame() {
    native_hud::set_host(Arc::new(Graph));
    let mut guest = FakeGuest::new();
    // The HUD's black overlay over a full-screen view: half black.
    let window = scene_extract::hud::WINDOW;
    for (i, v) in [0u16, 0, 480, 640].into_iter().enumerate() {
        guest.put_u16(window + 2 * i as u32, v);
    }
    let (colour, rect) = (0x1000, 0x1100);
    for (i, v) in [0.5f32, 0.0, 0.0, 0.0].into_iter().enumerate() {
        guest.put_f32(colour + 4 * i as u32, v);
    }
    for (i, v) in [0u16, 0, 480, 640].into_iter().enumerate() {
        guest.put_u16(rect + 2 * i as u32, v);
    }

    scene_step::begin(&guest, None);
    // A menu's dialog dim, as the rectangle fill makes it.
    let mut menu = Overlay::new(CANVAS);
    push_bitmap(&mut menu, &UiBitmap {
        texture: OverlayTexture::Bitmap { tag: 0xe001_0001, image: 1 },
        rect: [0.0, 0.0, 640.0, 480.0],
        uv: [0.0, 0.0, 1.0, 1.0],
        color: [0.0, 0.0, 0.0, 0.5],
        combiner: Combiner::Texture,
        sampler: Sampler::default(),
        blend: OverlayBlend::ALPHA,
    })
    .unwrap();
    native_hud::place_part(&mut guest, menu, "menu");
    let hud = native_hud::screen_rect(&guest, colour, rect).unwrap().expect("the black overlay");
    native_hud::place_part(&mut guest, hud, "hud");
    let fill = fade::Fade { mode: 1, colour: 0x8000_0000, complement: 0x80ff_ffff, rect: [0, 0, 640, 480] };
    native_hud::place_part(&mut guest, fade::plan(&fill, CANVAS).unwrap(), "fade");
    scene_step::seal();

    let scene = scene_step::last().expect("a sealed scene");
    let items = &scene.overlay.items;
    assert_eq!(items.len(), 3, "{items:?}");
    let count = |f: &dyn Fn(&frame_scene::OverlayItem) -> bool| items.iter().filter(|i| f(i)).count();
    assert_eq!(count(&|i| i.kind == OverlayKind::Quad), 1, "the menu's dim");
    assert_eq!(count(&|i| i.kind == OverlayKind::Fill && i.slot != ViewSlot::Fade && i.material.blend == OverlayBlend::ALPHA), 1, "the black overlay");
    assert_eq!(count(&|i| i.kind == OverlayKind::Fill && i.slot == ViewSlot::Fade), 1, "the fade");
}
