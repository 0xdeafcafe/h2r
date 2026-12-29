use level_packs::water_pack::Underwater;

use super::*;

// A fog colour channel (0.318), kept as written, not 1/pi.
#[allow(clippy::approx_constant)]
fn settings() -> Vec<Underwater> {
    vec![
        Underwater { name: "water_physics00".into(), murkiness: 1.0, fog_color: [0.318, 0.459, 0.659], ..Default::default() },
        Underwater { name: "water_physics01".into(), murkiness: 1.0, fog_color: [0.345, 0.58, 0.596], ..Default::default() },
    ]
}

/// The CPU reference of the fog: `fog + 0.5 T (scene - fog)`, `T =
/// exp(-murkiness * distance)`; at distance 0 half the scene shows, far
/// away only the fog.
#[test]
fn the_fog_formula_is_fog_plus_half_t_of_the_scene_less_fog() {
    let (scene, fog) = ([0.8, 0.4, 0.2], [0.1, 0.3, 0.5]);
    let near = fogged(scene, fog, 1.0, 0.0);
    for i in 0..3 {
        assert!((near[i] - (fog[i] + 0.5 * (scene[i] - fog[i]))).abs() < 1e-6);
    }
    let at2 = fogged(scene, fog, 1.0, 2.0);
    let t = (-2.0f32).exp();
    for i in 0..3 {
        assert!((at2[i] - (fog[i] + 0.5 * t * (scene[i] - fog[i]))).abs() < 1e-6);
    }
    let far = fogged(scene, fog, 1.0, 100.0);
    for i in 0..3 {
        assert!((far[i] - fog[i]).abs() < 1e-6);
    }
    assert_eq!(fogged(scene, fog, 0.0, 50.0), fogged(scene, fog, 5.0, 0.0), "no murk: the distance does not matter");
    assert!((transmittance(0.5, 2.0) - (-1.0f32).exp()).abs() < 1e-6);
}

/// The view adapter supplies the underwater decision. The renderer takes
/// the fog of the volume the eye is in, and the first where none holds it.
#[test]
// A fog colour channel (0.318), kept as written, not 1/pi.
#[allow(clippy::approx_constant)]
fn underwater_fog_is_that_of_the_volume_the_eye_is_in() {
    let first = [0.318, 0.459, 0.659];
    let mut all = settings();
    assert_eq!(select(&all, [0.0; 3]).unwrap().fog, first, "no volumes: the first setting");
    let wall = |x: f32| level_packs::water_pack::Volume { planes: vec![[1.0, 0.0, 0.0, x + 5.0], [-1.0, 0.0, 0.0, 5.0 - x]], flow: [0.0; 3] };
    all[0].volumes = vec![wall(0.0)];
    all[1].volumes = vec![wall(20.0), wall(40.0)];
    assert_eq!(select(&all, [1.0, 0.0, 0.0]).unwrap().fog, first);
    assert_eq!(select(&all, [41.0, 0.0, 0.0]).unwrap().fog, [0.345, 0.58, 0.596]);
    assert_eq!(select(&all, [30.0, 0.0, 0.0]).unwrap().fog, first, "between two volumes");
    assert_eq!(select(&[], [0.0; 3]), None, "no setting");
}

/// A look block written with no setting is untouched by the flag and fog
/// rows; with one it carries the flag and the fog.
#[test]
fn the_look_block_carries_the_flag_and_fog_only_under_water() {
    let mut block = [0.0f32; LOOK_FLOATS];
    block[4 * FLAG_ROW] = 1.0;
    set_look(&mut block, None);
    assert_eq!(block[4 * FLAG_ROW + 2], 0.0);
    assert_eq!(block[4 * FOG_ROW..4 * FOG_ROW + 4], [0.0; 4]);
    assert_eq!(block[4 * FLAG_ROW], 1.0, "the curve is left");
    set_look(&mut block, Some(&Active { murkiness: 0.5, fog: [0.1, 0.2, 0.3] }));
    assert_eq!(block[4 * FLAG_ROW + 2], 1.0);
    assert_eq!(block[4 * FOG_ROW..4 * FOG_ROW + 4], [0.1, 0.2, 0.3, 0.5]);
}

/// The world point a pixel and its view depth give is the point the view
/// projected there.
#[test]
fn a_pixel_and_its_depth_give_back_the_world_point() {
    // The eye at the origin looking along +y: clip x = x, clip y = z, w = y.
    let mut frame = [0.0f32; FRAME_FLOATS];
    frame[0..4].copy_from_slice(&[1.0, 0.0, 0.0, 0.0]);
    frame[4..8].copy_from_slice(&[0.0, 0.0, 1.0, 0.0]);
    frame[12..16].copy_from_slice(&[0.0, 1.0, 0.0, 0.0]);
    frame[16..20].copy_from_slice(&[400.0, -300.0, 0.0, 0.0]);
    frame[20..24].copy_from_slice(&[400.0, 300.0, 0.0, 0.0]);
    frame[24..28].copy_from_slice(&[800.0, 600.0, 0.0, 0.0]);
    let size = [800.0, 600.0];
    for p in [[2.0f32, 10.0, 1.0], [-3.0, 4.0, -0.5], [0.0, 30.0, 2.0]] {
        let w = p[1];
        let window = [p[0] / w * 400.0 + 400.0, p[2] / w * -300.0 + 300.0];
        let got = world_at(&frame, window, size, w);
        for i in 0..3 {
            assert!((got[i] - p[i]).abs() < 1e-3, "{p:?}: {got:?}");
        }
    }
}

/// The stage's WGSL validates behind the view block: naga parses it (no
/// reserved word as an identifier: `from`, `ref`, `type`) and checks it.
#[test]
fn the_underwater_wgsl_validates() {
    let source = format!("{}\n{}", crate::family::VIEW, WGSL);
    let module = wgpu::naga::front::wgsl::parse_str(&source).unwrap();
    wgpu::naga::valid::Validator::new(wgpu::naga::valid::ValidationFlags::all(), wgpu::naga::valid::Capabilities::all()).validate(&module).unwrap();
}

/// The water shader's surface-from-below branch is the same formula,
/// guarded by the look block's flag.
#[test]
fn the_water_shader_has_the_surface_from_below_branch() {
    let w = crate::water::WGSL;
    assert!(w.contains("look.curves.z > 0.5"));
    assert!(w.contains("exp(-look.under.w * distance)"));
}
