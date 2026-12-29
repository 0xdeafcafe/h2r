//! Halo 3's luminance feedback (docs/games/h3/materials.md, "Exposure"):
//! default.xex 0x8216b4b8's law over synthetic measures, the
//! `exposure_downsample` measure over synthetic grids, the frame's
//! luminance back from what the family wrote, and the GPU reduction of a
//! frame to the grid. Invented values only.

use std::sync::Arc;

use level_packs::lightmap_bundle::{Bundle, Exposure, Feedback, Manifest};
use h3_render::exposure::{Driver, EPSILON, GRID, Law, Reducer, luminance, measure};
use h3_render::reference::to_screen;

/// Guardian's settings (`levels\multi\guardian\guardian`'s `cfxs`): the
/// feedback on, 1.25 to 2.5 stops, target -4.4739, rate 0.02, a window of
/// one frame, the measure's blend 0.2.
const GUARDIAN: Exposure = Exposure {
    auto: true,
    exposure: 0.0,
    minimum: 1.25,
    maximum: 2.5,
    auto_target: -4.4739,
    alt: None,
    feedback: Some(LAW),
};
const LAW: Feedback = Feedback { rate: 0.02, window: 1.0 / 30.0, blend: 0.2 };

fn law() -> Law {
    Law::new(GUARDIAN, LAW)
}

/// A scene of log2 luminance `scene` at 0 stops measures `scene + stops`
/// at the stops it was drawn with: each stop doubles the exposed frame.
fn settle(l: &mut Law, scene: f32, frames: usize) -> f32 {
    for _ in 0..frames {
        let drawn = l.stops;
        l.step(Some(scene + drawn));
    }
    l.stops
}

#[test]
fn the_law_starts_at_the_clamped_exposure() {
    let l = law();
    assert_eq!((l.stops, l.previous), (1.25, 1.25), "exposure 0 under the 1.25 minimum");
    let fixed = Law::new(Exposure { auto: false, exposure: 2.0, ..GUARDIAN }, LAW);
    assert_eq!(fixed.stops, 2.0);
}

/// The target is the last stops plus the target less the measure; a
/// bright frame lowers it, a dark one raises it.
#[test]
fn the_target_is_the_last_stops_plus_the_target_less_the_measure() {
    let l = law();
    assert!((l.target(Some(-4.4739)) - 1.25).abs() < 1e-6, "on target: no change");
    assert!((l.target(Some(-3.4739)) - 0.25).abs() < 1e-6, "a stop too bright");
    assert!((l.target(Some(-5.4739)) - 2.25).abs() < 1e-6, "a stop too dark");
    // Before the first readback retail reads 0.
    assert!((l.target(None) - (1.25 - 4.4739)).abs() < 1e-6);
    // The feedback off: the settings' exposure.
    assert_eq!(Law::new(Exposure { auto: false, exposure: 2.0, ..GUARDIAN }, LAW).target(Some(9.0)), 2.0);
}

/// Each frame the stops move `min(rate, 0.05 |distance|)` of the way to
/// the clamped target.
#[test]
fn a_step_moves_at_most_rate_of_the_way() {
    // Far: 2 stops too dark, the target past the 2.5 maximum: 0.02 of
    // the way to 2.5.
    let mut l = law();
    let s = l.step(Some(-4.4739 - 2.0));
    assert!((s - (1.25 + 0.02 * 1.25)).abs() < 1e-6, "{s}");
    assert_eq!(l.previous, 1.25);
    // Near: 0.1 stops off, rate 0.05 * 0.1 = 0.005.
    let mut l = Law::new(Exposure { exposure: 2.0, ..GUARDIAN }, LAW);
    let s = l.step(Some(-4.4739 - 0.1));
    assert!((s - (2.0 + 0.005 * 0.1)).abs() < 1e-6, "{s}");
    // On target: no move.
    let mut l = law();
    assert_eq!(l.step(Some(-4.4739)), 1.25);
}

/// A scene settles where its measure meets the target, inside the
/// bounds: `target - scene`, else the bound.
#[test]
fn a_scene_settles_on_the_target_inside_the_bounds() {
    // log2 luminance -6.2739 at 0 stops: 1.8 stops meets the target.
    let mut l = law();
    let s = settle(&mut l, -6.2739, 3000);
    assert!((s - 1.8).abs() < 0.02, "{s}");
    // Brighter than the minimum allows: held at 1.25.
    let mut l = law();
    assert!((settle(&mut l, -3.0, 3000) - 1.25).abs() < 1e-3);
    // Darker than the maximum allows: held at 2.5.
    let mut l = law();
    assert!((settle(&mut l, -9.0, 3000) - 2.5).abs() < 0.02);
    // A bright scene after a dark one comes down.
    let mut l = law();
    let dark = settle(&mut l, -6.9739, 3000);
    let bright = settle(&mut l, -6.0, 3000);
    assert!(dark > 2.4 && bright < dark && (bright - 1.5261).abs() < 0.02, "{dark} {bright}");
}

/// 0x8216b4b8's clamp: a target at or past the maximum, or a minimum
/// past the maximum, takes the maximum.
#[test]
fn the_target_is_clamped_as_retail_clamps() {
    let mut l = Law::new(Exposure { minimum: 3.0, maximum: 2.0, exposure: 2.0, ..GUARDIAN }, LAW);
    assert_eq!(l.stops, 2.0);
    assert_eq!(l.step(Some(9.0)), 2.0, "the maximum, whatever the target");
}

/// The window: the stops move up only when every target of the last
/// `window * 30` frames is above them (down: below).
#[test]
fn the_stops_move_only_past_every_target_of_the_window() {
    assert_eq!(law().window_frames(), 1, "1/30 s: one frame");
    assert_eq!(Law::new(GUARDIAN, Feedback { window: 0.0, ..LAW }).window_frames(), 1);
    assert_eq!(Law::new(GUARDIAN, Feedback { window: 10.0, ..LAW }).window_frames(), 60);
    let six = Feedback { window: 0.2, ..LAW };
    let mut l = Law::new(Exposure { exposure: 2.0, ..GUARDIAN }, six);
    assert_eq!(l.window_frames(), 6);
    // Five frames on target (2 stops), then a dark one: its target is
    // above, but the window's others are not.
    for _ in 0..5 {
        assert_eq!(l.step(Some(-4.4739)), 2.0);
    }
    assert_eq!(l.step(Some(-5.4739)), 2.0, "held by the window");
    // Five more dark frames fill the window with targets above: it moves.
    let mut moved = 2.0;
    for _ in 0..5 {
        moved = l.step(Some(-5.4739));
    }
    assert!(moved > 2.0, "{moved}");
}

/// The feedback off: the stops still move toward the settings' exposure
/// at the same rate.
#[test]
fn the_feedback_off_moves_to_the_exposure() {
    let mut l = Law::new(Exposure { auto: false, exposure: 2.0, minimum: 1.0, ..GUARDIAN }, LAW);
    l.stops = 1.0;
    let s = l.step(None);
    assert!((s - 1.02).abs() < 1e-6, "{s}");
    for _ in 0..3000 {
        l.step(None);
    }
    assert!((l.stops - 2.0).abs() < 0.02, "{}", l.stops);
}

fn even(w: usize, h: usize) -> Vec<f32> {
    vec![1.0; w * h]
}

/// `exposure_downsample`: an even frame measures its log2 luminance.
#[test]
fn an_even_frame_measures_its_log_luminance() {
    let (w, h) = (GRID.0 as usize, GRID.1 as usize);
    for y in [1.0f32, 0.25, 0.01] {
        let m = measure(&vec![y; w * h], &even(w, h), w, h, 0.2).unwrap();
        assert!((m - (y + EPSILON).log2()).abs() < 1e-4, "{y}: {m}");
    }
    // Black: log2(1e-5).
    let m = measure(&vec![0.0; w * h], &even(w, h), w, h, 0.0).unwrap();
    assert!((m - EPSILON.log2()).abs() < 1e-3, "{m}");
}

/// The blend: 0 the mean of the taps' logs, 1 the log of their mean.
#[test]
fn the_blend_mixes_the_mean_log_and_the_log_mean() {
    let (w, h) = (18, 10);
    // The taps read columns 5 to 12: 5 to 8 at 1, 9 to 12 at 0.25.
    let grid: Vec<f32> = (0..w * h).map(|i| if i % w < 9 { 1.0 } else { 0.25 }).collect();
    let mean_log = measure(&grid, &even(w, h), w, h, 0.0).unwrap();
    let log_mean = measure(&grid, &even(w, h), w, h, 1.0).unwrap();
    assert!((mean_log + 1.0).abs() < 1e-3, "{mean_log}");
    assert!((log_mean - 0.625f32.log2()).abs() < 1e-3, "{log_mean}");
    let mixed = measure(&grid, &even(w, h), w, h, 0.2).unwrap();
    assert!((mixed - (0.2 * log_mean + 0.8 * mean_log)).abs() < 1e-4, "{mixed}");
}

/// The weight map: texels it weighs 0 do not count, nor do texels the
/// taps never read (outside the centre's eight columns).
#[test]
fn the_weight_map_chooses_what_counts() {
    let (w, h) = (18, 10);
    let mut grid = vec![0.25f32; w * h];
    for y in 0..h {
        grid[y * w] = 1000.0;
        grid[y * w + 17] = 1000.0;
    }
    let m = measure(&grid, &even(w, h), w, h, 0.0).unwrap();
    assert!((m - 0.25f32.log2()).abs() < 1e-3, "the outer columns are not read: {m}");
    // Weigh only the left half of the read columns: they alone count.
    let bright: Vec<f32> = (0..w * h).map(|i| if i % w < 9 { 1.0 } else { 0.25 }).collect();
    let left: Vec<f32> = (0..w * h).map(|i| if i % w < 9 { 1.0 } else { 0.0 }).collect();
    let m = measure(&bright, &left, w, h, 0.0).unwrap();
    assert!(m.abs() < 1e-3, "{m}");
    // Nothing weighed: no measure.
    assert_eq!(measure(&bright, &vec![0.0; w * h], w, h, 0.0), None);
}

/// What the family wrote gives back the exposed luminance it drew, up to
/// the LDR target's 1.
#[test]
fn the_frame_gives_back_the_exposed_luminance() {
    for x in [0.0f32, 0.05, 0.3, 0.7, 1.0] {
        let v = to_screen(x);
        let y = luminance([v; 3]);
        assert!((y - x).abs() < 1e-4, "{x}: {y}");
    }
    assert!((luminance([to_screen(4.0); 3]) - 1.0).abs() < 1e-5, "past white is white");
    // intensity_vector: green counts most.
    let g = luminance([0.0, to_screen(0.5), 0.0]);
    assert!((g - 0.587 * 0.5).abs() < 1e-4, "{g}");
}

/// The GPU reduction: each cell of the grid the mean luminance of its
/// texels, inside the view's rect.
#[test]
fn the_reduction_gives_each_cell_its_mean_luminance() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    // A 40 by 24 frame; the view is the 36 by 20 at (2, 2): each cell 2
    // by 2. A cell's texels: x in 0..1 by column, the row's in the other.
    let (fw, fh) = (40u32, 24u32);
    let exposed = |cx: u32, cy: u32, k: u32| 0.02 + 0.05 * (cx % 10) as f32 + 0.01 * cy as f32 + 0.004 * k as f32;
    let mut bytes = vec![0u8; (fw * fh * 4) as usize];
    let mut want = vec![0.0f32; 180];
    for y in 0..fh {
        for x in 0..fw {
            let (vx, vy) = (x as i32 - 2, y as i32 - 2);
            let v = if (0..36).contains(&vx) && (0..20).contains(&vy) {
                let (cx, cy, k) = (vx as u32 / 2, vy as u32 / 2, (vx as u32 % 2) + 2 * (vy as u32 % 2));
                let byte = (to_screen(exposed(cx, cy, k)) * 255.0).round() as u8;
                want[(cy * 18 + cx) as usize] += luminance([f32::from(byte) / 255.0; 3]) / 4.0;
                byte
            } else {
                255
            };
            let at = ((y * fw + x) * 4) as usize;
            bytes[at..at + 4].copy_from_slice(&[v, v, v, 255]);
        }
    }
    let texture = ctx.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: fw, height: fh, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    ctx.queue.write_texture(
        wgpu::TexelCopyTextureInfo { texture: &texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        &bytes,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * fw), rows_per_image: Some(fh) },
        wgpu::Extent3d { width: fw, height: fh, depth_or_array_layers: 1 },
    );
    let view = texture.create_view(&Default::default());
    let mut r = Reducer::new(&ctx.device, GRID);
    assert_eq!(r.harvest(), None, "nothing read yet");
    let commands = r.record(&ctx.queue, &view, [2, 2, 36, 20]).expect("a free slot");
    let mut encoder = ctx.device.create_command_encoder(&Default::default());
    commands(&mut encoder);
    // Asked again, the slot is not written twice.
    commands(&mut encoder);
    ctx.queue.submit([encoder.finish()]);
    ctx.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let got = r.harvest().expect("the slot mapped");
    assert_eq!(got.len(), 180);
    for (i, (g, w)) in got.iter().zip(&want).enumerate() {
        assert!((g - w).abs() < 2e-4, "cell {i}: {g} against {w}");
    }
    assert_eq!(r.harvest(), None, "read once");
}

#[test]
fn the_reduction_wgsl_validates() {
    let source = h3_render::exposure::REDUCE_WGSL.as_str();
    let module = naga::front::wgsl::parse_str(source).unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));
    naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::empty())
        .validate(&module)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));
}

/// The BSPs of a level are a world each and the frame is measured once: they
/// have one exposure. Before they shared it only the last BSP made followed
/// the frame, and the rest of a mission stayed at its lowest stops.
#[test]
fn the_bsps_of_a_level_share_one_exposure() {
    let bsp = |index: u16, exposure: Exposure| {
        let mut manifest = Manifest::new("mission", 1, u32::from(index), index, content_hash::Sha256([0; 32]), "import", 1, Vec::new());
        manifest.exposure = Some(exposure);
        Bundle::halo2(manifest, Vec::new())
    };
    let first = Driver::shared(Some(&bsp(0, GUARDIAN))).unwrap();
    let last = Driver::shared(Some(&bsp(1, GUARDIAN))).unwrap();
    assert!(Arc::ptr_eq(&first, &last));
    let other = Driver::shared(Some(&bsp(0, Exposure { minimum: 0.5, ..GUARDIAN }))).unwrap();
    assert!(!Arc::ptr_eq(&first, &other), "another level's settings");
    assert!(Driver::shared(None).is_none());
}
