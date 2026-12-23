//! World material layers and their slots in the frame scene.

/// The structure material passes drawn in back-to-front order.
pub const TRANSPARENT_LAYER: u8 = 15;

/// World layers scheduled by [`world_slot`].
pub const WORLD_LAYERS: [u8; 8] = [1, 2, 3, 5, 7, 8, 17, 20];

/// The view slot a world layer draws in; `None` for any other layer.
pub fn world_slot(layer: u8) -> Option<frame_scene::ViewSlot> {
    use frame_scene::ViewSlot;
    match layer {
        1 | 3 | 5 | 8 | 20 => Some(ViewSlot::OpaqueBase),
        7 => Some(ViewSlot::ShadowsAndLayer7),
        2 => Some(ViewSlot::Layer2),
        17 => Some(ViewSlot::Layer17),
        _ => None,
    }
}
