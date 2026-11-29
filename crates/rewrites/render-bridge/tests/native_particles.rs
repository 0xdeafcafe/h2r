#![cfg(feature = "native-render")]
use render_bridge::native_particles::{NativeParticles, DYNAMIC_QUAD_READY};
use hooks::plan::Base;
use hooks::{Registry, Switches};

#[test]
fn no_parent_update_skip() {
    use render_bridge::native_particle_walk::WALK;
    let mut r = Registry::new(Switches::defaults());
    r.add(&NativeParticles).unwrap();
    let plan = r.build(&Base).unwrap();
    // Three dynamic boundary hooks, six immediate leaf sites,
    // two callback observers, two billboard producers, three material hooks
    // (particle material, particle setup, contrail material), and the walk.
    use render_bridge::effect_materials::{CONTRAIL_MATERIAL, PARTICLE_MATERIAL, PARTICLE_SETUP};
    for point in [PARTICLE_MATERIAL, PARTICLE_SETUP, CONTRAIL_MATERIAL] {
        assert!(plan.chains.contains_key(&point.base), "missing {}", point.name);
    }
    assert_eq!(plan.chains.len(), 3 + 6 + 2 + 2 + 3 + 1);
    let walk = plan.chains.get(&WALK.base).expect("the walk's chain");
    assert_eq!(walk.point.base, engine::particle_walk::ENTRY);
    assert!(walk.implement.as_ref().is_some_and(|h| h.replaces_guest()), "no callback runs the guest walk");
    use guest_layout::points::scene_effects::{EFFECT_LAYERED_A, EFFECT_LAYERED_B, FLARE_REFLECTION_DRAW};
    for point in [EFFECT_LAYERED_A, EFFECT_LAYERED_B] {
        assert!(!plan.chains.contains_key(&point.base), "layered geometry belongs to transparents");
    }
    for point in [&FLARE_REFLECTION_DRAW, &guest_layout::points::LIGHT_VOLUME_SPRITES] {
        assert!(plan.chains.contains_key(&point.base), "missing billboard producer {}", point.name);
    }
    assert!(!plan.chains.contains_key(&guest_layout::points::scene_effects::PARTICLE_EMIT_READY.base), "the walk answers or panics: no emitter hook");
    assert!(!plan.chains.contains_key(&native_render::particles::EMIT_QUAD), "the walk replaces the emit observer");
    assert!(plan.chains.contains_key(&DYNAMIC_QUAD_READY.base));
    assert!(
        !plan.chains.contains_key(&native_render::effect_geometry::DYNAMIC_DRAW),
        "the dynamic draws are answered at their quad and publish sites"
    );
    let scene = guest_layout::points::scene_effects::instruction_entries().collect::<Vec<_>>();
    for chain in plan.chains.values().filter(|c| c.point.name.starts_with("EFFECT_IMMEDIATE_")) {
        assert!(scene.contains(&chain.point.base));
    }
    assert_eq!(plan.chains.values().filter(|c| c.point.name.starts_with("EFFECT_IMMEDIATE_")).count(), 6);
    assert!(!plan.chains.values().any(|c| c.point.name.starts_with("FLARE_DRAW_")), "the flare fans are Rust");
    for chain in plan.chains.values() {
        assert_ne!(chain.point.base, native_render::particles::RENDER_UPDATE);
        assert!(chain.render_thread().is_ok());
        assert!(!chain.needs_shadow());
    }
}
