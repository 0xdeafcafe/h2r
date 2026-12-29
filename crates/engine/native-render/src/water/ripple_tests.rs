use super::*;

fn validate(source: &str) {
    let module = wgpu::naga::front::wgsl::parse_str(source).unwrap();
    wgpu::naga::valid::Validator::new(wgpu::naga::valid::ValidationFlags::all(), wgpu::naga::valid::Capabilities::all()).validate(&module).unwrap();
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-5
}

/// The stamp pass's shader and the step pass's parse and validate (WGSL
/// reserves words such as `from`, `ref` and `type`; the parse is the check).
#[test]
fn the_ripple_passes_validate() {
    validate(&stamp_source());
    validate(STEP_WGSL);
}

/// The water module carries the same warp text the stamp pass does, reads the
/// ripple buffer, and gates every read on the window's `w`.
#[test]
fn the_water_reads_the_ripple_buffer_behind_its_gate() {
    let water = super::super::WGSL;
    for needle in ["ripple_window", "ripple_slope", "ripple_uv(", "ripple_on()"] {
        assert!(water.contains(needle), "{needle}");
    }
    let source = super::super::source(&super::super::Light { wgsl: String::new(), entries: Vec::new(), view_bytes: 0, sun: None });
    assert!(source.contains(WARP_WGSL));
}

/// The window maps the eye to the middle, the radius to the edge's half-way
/// square root, and is symmetric.
#[test]
fn the_window_warps_by_a_square_root() {
    let eye = [10.0, -4.0];
    let window = Window::around(eye);
    assert_eq!(window.radius, 24.0);
    assert_eq!(window.uv(eye), [0.5, 0.5]);
    // A quarter of the radius out along +x lands at sqrt(1/4) = 0.5 of the half-width.
    let q = window.uv([eye[0] + 6.0, eye[1]]);
    assert!(near(q[0], 0.75) && near(q[1], 0.5), "{q:?}");
    let m = window.uv([eye[0] - 6.0, eye[1]]);
    assert!(near(m[0], 0.25), "{m:?}");
    // The radius is the edge; past it clamps.
    assert!(near(window.uv([eye[0] + 24.0, eye[1]])[0], 1.0));
    assert_eq!(window.uv([eye[0] + 1000.0, eye[1]])[0], 1.0);
}

/// Halo 3's window lies ahead of an eye that looks along the water, 38
/// units and hardly a unit behind, and goes back round one looking down.
#[test]
fn the_window_of_water_with_waves_lies_ahead_of_the_eye() {
    // Looking along +y, 70 degrees across at 16:9.
    let across = 1.0 / 35f32.to_radians().tan();
    let mut view = [[0.0; 4]; 8];
    view[0] = [across, 0.0, 0.0, 0.0];
    view[1] = [0.0, 0.0, across * 16.0 / 9.0, 0.0];
    view[3] = [0.0, 1.0, 0.0, 0.0];
    view[7] = [3.0, 5.0, 1.0, 0.0];
    let eye = Eye::of(&view);
    assert_eq!(eye.at, [3.0, 5.0]);
    assert!(near(eye.ahead[0], 0.0) && near(eye.ahead[1], WINDOW_SHIFT), "{eye:?}");
    let window = Window::ahead(eye);
    assert!(near(window.uv([3.0, 5.0])[1], 0.025));
    assert!(near(window.uv([3.0, 5.0 + 38.025])[1], 1.0));
    assert!(window.uv([3.0, 5.0 + 30.0])[1] < 0.95);
    // Straight down: the eye in the middle again.
    view[1] = [0.0, across * 16.0 / 9.0, 0.0, 0.0];
    view[3] = [0.0, 0.0, -1.0, 0.0];
    assert_eq!(Eye::of(&view).ahead, [0.0; 2]);
    // Rows scaled as one, as the game's are by its depth range, change nothing.
    view[3] = [0.0, 0.6, -0.8, 0.0];
    let once = Eye::of(&view);
    let scaled: Vec<[f32; 4]> = view.iter().enumerate().map(|(k, r)| if k == 7 { *r } else { r.map(|v| v * 9.0) }).collect();
    let twice = Eye::of(&scaled);
    assert!(near(once.ahead[1], twice.ahead[1]) && once.ahead[1] > 0.0, "{once:?} {twice:?}");
}

#[test]
fn a_nearby_stamp_on_a_large_triangle_samples_its_actual_position() {
    let eye = [319., 15.];
    let window = Window::around(eye);
    let uv = |p| window.uv(p);
    // At 2 units along a 10-unit edge, interpolating warped endpoints
    // puts the sample outside even the expanded wake.
    let at = uv([319., 17.])[1];
    let interpolated = 0.8 * uv(eye)[1] + 0.2 * uv([319., 25.])[1];
    assert!(interpolated < uv([319., 16.])[1]);
    assert!((at - interpolated) * BUFFER_SIZE as f32 > 15.);
    let water = super::super::WGSL;
    assert!(water.contains("out.ripple_world = i.position.xy;"));
    assert!(water.contains("let contact_uv = ripple_uv(v.ripple_world, ripple_window);"));
}

/// A hand case of the stamp: a particle with no ring, pattern red 1, alpha
/// 1, amplitude 0.5 gives height 0.25 and a window weight that is 1 inside
/// the falloff and 0 outside the outer radius; a ring multiplies by the cosine.
#[test]
fn a_stamp_texel_is_pattern_times_amplitude_and_a_window() {
    let p = GpuParticle { a: [0.0, 0.0, 1.0, 0.5], b: [-1.0, 0.0, 1.0, 1.0], c: [0.0, 0.5, 0.0, 0.0] };
    let centre = stamp_texel([1.0, 1.0], [0.5, 0.5], &p);
    assert!(near(centre[0], 0.25) && near(centre[1], 1.0), "{centre:?}");
    // d = 0.75 (u = 0.875): inside the outer radius, half the falloff: 0.5.
    let edge = stamp_texel([1.0, 1.0], [0.875, 0.5], &p);
    assert!(near(edge[1], 0.5), "{edge:?}");
    // d = 1.2: outside.
    assert_eq!(stamp_texel([1.0, 1.0], [0.5, 1.1], &p)[1], 0.0);
    // The pattern's centre value (0.5) adds nothing; its alpha scales the weight.
    let flat = stamp_texel([0.5, 0.25], [0.5, 0.5], &p);
    assert!(near(flat[0], 0.0) && near(flat[1], 0.25), "{flat:?}");
    // A live ring: phase 0, no distance: cos 0 = 1; at d * freq = pi: -1.
    let r = GpuParticle { b: [0.0, std::f32::consts::PI, 1.0, 1.0], ..p };
    assert!(near(stamp_texel([1.0, 1.0], [0.5, 0.5], &r)[0], 0.25));
    assert!(near(stamp_texel([1.0, 1.0], [1.0, 0.5], &r)[0], -0.25), "{:?}", stamp_texel([1.0, 1.0], [1.0, 0.5], &r));
    // A faded-out particle (fade 0.01 or less) has no window.
    let gone = GpuParticle { b: [-1.0, 0.0, 0.0, 1.0], ..p };
    assert_eq!(stamp_texel([1.0, 1.0], [0.5, 0.5], &gone)[1], 0.0);
}

/// A hand case of the step: height 0.5 with neighbours 0.7 (right) and 0.3
/// (down) at the middle gives height 0.75, slopes 0.6 and 0.4 and the weight;
/// at the edge the mask zeroes it to the neutral 0.5.
#[test]
fn a_step_texel_is_biased_height_slopes_and_weight() {
    let o = step_texel([0.5, 0.8], 0.7, 0.3, [0.5, 0.5]);
    assert!(near(o[0], 0.75) && near(o[1], 0.6) && near(o[2], 0.4) && near(o[3], 0.8), "{o:?}");
    let e = step_texel([0.5, 0.8], 0.7, 0.3, [0.0, 0.5]);
    assert_eq!(e, [0.5, 0.5, 0.5, 0.0]);
    // Just inside the mask's ramp (0.497 - |u - 0.5| = 0.005 at u = 0.002): half.
    let half = step_texel([0.0, 1.0], 0.0, 0.0, [0.5 - 0.492, 0.5]);
    assert!((half[3] - 0.5).abs() < 1e-3, "{half:?}");
    // Flat height 0: everything neutral except the weight.
    let flat = step_texel([0.0, 0.3], 0.0, 0.0, [0.5, 0.5]);
    assert!(near(flat[0], 0.5) && near(flat[1], 0.5) && near(flat[2], 0.5) && near(flat[3], 0.3));
}

/// Several shots on one spot stamp over each other and the additive blend sums
/// their window weights past 1. The water mixes `lit` to foam by that weight
/// (`mix(banked, foam, amount)`), so an unclamped 3 extrapolates the colour to
/// twice the foam's distance beyond it: the "super weird colour" on a shot water.
#[test]
fn overlapping_stamps_do_not_push_the_foam_weight_past_one() {
    let p = GpuParticle { a: [0.0, 0.0, 1.0, 1.0], b: [-1.0, 0.0, 1.0, WINDOW_OUTER], c: [0.0, WINDOW_FALLOFF, 0.0, 0.0] };
    let one = stamp_texel([0.5, 1.0], [0.5, 0.5], &p)[1];
    assert!(near(one, 1.0), "{one}");
    let summed = 3.0 * one;
    let o = step_texel([0.0, summed], 0.0, 0.0, [0.5, 0.5]);
    assert!(near(o[3], 1.0), "{o:?}");
    // What the unclamped weight did to the colour: banked 0.2, foam 0.9.
    let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
    assert!(mix(0.2, 0.9, summed) > 2.0);
    assert!(mix(0.2, 0.9, o[3]) <= 0.9 + 1e-6);
    let src = include_str!("ripple_step.wgsl");
    assert!(src.contains("clamp(here.y, 0.0, 1.0)"));
    assert!(super::super::WGSL.contains("amount = clamp(max(amount, froth), 0.0, 1.0);"));
}

/// Stamps age out: a particle is live until its life, fades to nothing, and
/// the ring drops its oldest past the maximum.
#[test]
fn stamps_age_out() {
    let mut p = Particles::default();
    let mut s = Stamp::new([1.0, 2.0], 0.5, 2.0);
    s.life = 1.0;
    s.rings = 2.0;
    s.spread = 3.0;
    p.spawn(s);
    let g = p.gpu()[0];
    assert_eq!((g.a[0], g.a[1], g.a[2], g.a[3]), (1.0, 2.0, 0.5, 2.0));
    assert!(near(g.b[1], 2.0 * std::f32::consts::TAU) && near(g.b[2], 1.0));
    p.advance(0.5);
    let g = p.gpu()[0];
    assert!(near(g.a[2], 1.0) && near(g.a[3], 1.0) && near(g.b[2], 0.5), "{g:?}");
    assert!(near(g.b[0], 0.5 * RING_SPEED));
    p.advance(0.6);
    assert!(p.is_empty());
    for k in 0..MAX_PARTICLES + 5 {
        p.spawn(Stamp::new([k as f32, 0.0], 1.0, 1.0));
    }
    assert_eq!(p.len(), MAX_PARTICLES);
    assert_eq!(p.gpu()[0].a[0], 5.0);
    // A stamp without a ring has no phase; a pattern past the array is clamped.
    let mut q = Particles::default();
    q.spawn(Stamp { pattern: 9, ..Stamp::new([0.0; 2], 1.0, 1.0) });
    assert!(q.gpu()[0].b[0] < -0.01 && q.gpu()[0].c[0] == (PATTERN_SLICES - 1) as f32);
}

/// With no ripple the water is as it was: every read of the ripple buffer
/// in `water.wgsl` sits behind `ripple_on()` / `ripple_live`, and the neutral
/// texel (what a step over an empty height buffer gives) adds no slope and
/// no foam, so the ungated terms are zero.
#[test]
fn no_ripple_changes_nothing() {
    let water = super::super::WGSL;
    let reads: Vec<usize> = water.match_indices("textureSampleLevel(ripple_slope").map(|(i, _)| i).collect();
    assert_eq!(reads.len(), 2, "the vertex and the fragment read it");
    for at in reads {
        let before = &water[at.saturating_sub(200)..at];
        assert!(before.contains("if (ripple_on())") || before.contains("if (ripple_live)"), "an ungated read: {before}");
    }
    let empty = step_texel([0.0, 0.0], 0.0, 0.0, [0.5, 0.5]);
    assert_eq!(empty, [0.5, 0.5, 0.5, 0.0]);
    let slope = [(empty[2] - 0.5) * SLOPE_GAIN, (empty[1] - 0.5) * SLOPE_GAIN];
    assert_eq!(slope, [0.0, 0.0]);
}

/// Contacts are held to the newest few and taken once.
#[test]
fn contacts_are_taken_once() {
    take_contacts();
    for k in 0..MAX_CONTACTS + 3 {
        note_contact(Contact { position: [k as f32, 0.0, 0.0], scale: 1.0 });
    }
    let got = take_contacts();
    assert_eq!(got.len(), MAX_CONTACTS);
    assert_eq!(got[0].position[0], 3.0);
    assert!(take_contacts().is_empty());
}
