#![cfg(feature = "native-render")]
use frame_scene::ViewSlot;
use guest_layout::points;
use hooks::{Registry, Switches, plan::Base};
use render_bridge::{
    cut::{self, CUTS},
    native_lights::NativeLights,
    native_shadows::{self, NativeShadows},
    producers::{self, Status},
};

#[test]
fn object_shadows_draw_before_layer_7() {
    // The list is cut whole, and the census says so.
    let cut = CUTS.iter().find(|c| c.name == "object_shadows").unwrap();
    assert_eq!((cut.entry, cut.pop), (0x0003_35e0, 4));
    assert!(cut::OWN_PRODUCER.contains(&"object_shadows"));
    cut::check(CUTS).unwrap();
    let row = &producers::REGISTRY[producers::row("object_shadows").unwrap()];
    assert_eq!(row.status, Status::Native);
    // Slot 3 holds the shadows, then layer 7; the lights follow in slot 4.
    assert_eq!(native_shadows::SLOT, ViewSlot::ShadowsAndLayer7);
    assert_eq!(native_shadows::SLOT.number(), Some(3));
    assert!(ViewSlot::DecalsMode0 < native_shadows::SLOT);
    assert!(native_shadows::SLOT < ViewSlot::LightAccumulation);
}

#[test]
fn on_places_the_layer_end_and_filter_hooks_with_lights() {
    let switches = Switches::parse("").unwrap();
    let mut r = Registry::new(switches);
    r.add(&NativeLights).unwrap();
    r.add(&NativeShadows).unwrap();
    let plan = r.build(&Base).unwrap();
    for point in [&points::LAYER_END, &points::SCREEN_CONVOLUTION_BLUR] {
        let chain = plan
            .chains
            .values()
            .find(|c| c.point.base == point.base)
            .unwrap();
        assert!(chain.render_thread().is_ok(), "{}", point.name);
    }
}
