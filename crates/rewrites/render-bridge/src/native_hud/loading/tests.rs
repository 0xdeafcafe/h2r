use super::*;
use frame_scene::OverlayKind;
use guest_layout::FlatMemory;

fn near(a: f32, b: f32) {
    assert!((a - b).abs() < 1e-5, "{a} != {b}");
}

#[test]
fn progress_is_the_floats_value_clamped_else_the_fade_over_its_length() {
    let mut i = Inputs { now: 10.0, start: 8.0, progress: Some(0.4), duration: 0.0 };
    near(progress(&i), 0.4);
    i.progress = Some(-3.0);
    near(progress(&i), 0.0);
    i.progress = Some(7.0);
    near(progress(&i), 1.0);
    // No float: two seconds in of a four second fade.
    i.progress = None;
    i.duration = 4.0;
    near(progress(&i), 0.5);
    // Before the opening clock, and long after it.
    i.now = 7.0;
    near(progress(&i), 0.0);
    i.now = 100.0;
    near(progress(&i), 1.0);
    // No float and no length: the share stays 0.
    i.duration = 0.0;
    near(progress(&i), 0.0);
}

#[test]
fn the_fade_in_keeps_92_parts_and_takes_8_of_the_share() {
    let mut t = Timers::default();
    near(t.fade_in(0.5, 0.0), 0.04);
    near(t.fade_in(0.5, 0.0), 0.04 * 0.92 + 0.04);
    // The factor never leaves 0..1.
    let mut t = Timers { smooth: 5.0, sweep: 0.0 };
    assert_eq!(t.fade_in(0.5, 0.0), 1.0);
    // A share of 0.999 is 1 at once, whatever the state.
    let mut t = Timers::default();
    assert_eq!(t.fade_in(0.999, 0.0), 1.0);
    assert_eq!(t.fade_in(1.0, 0.0), 1.0);
    // A negative share adds nothing.
    let mut t = Timers { smooth: 0.5, sweep: 0.0 };
    near(t.fade_in(-1.0, 0.0), 0.46);
}

#[test]
fn the_sweep_starts_once_the_factor_passes_0_15() {
    let mut t = Timers::default();
    t.start_sweep(0.15, 3.0);
    assert_eq!(t.sweep, 0.0);
    t.start_sweep(0.2, 3.5);
    assert_eq!(t.sweep, 3.5);
    t.start_sweep(0.9, 4.0);
    assert_eq!(t.sweep, 3.5, "stamped once");
}

#[test]
fn a_rows_phase_is_quadratic_until_its_delay_then_linear() {
    // Not started.
    assert_eq!(row_phase(0.0, 1.0, 5.0, 0), 0.0);
    // Sweep at 3, opened at 1: d is 2.2 for row 0, 2.7 for row 1.
    let (sweep, start) = (3.0, 1.0);
    near(row_phase(sweep, start, 3.0, 0), 0.0);
    near(row_phase(sweep, start, 3.0 + 1.1, 0), 0.25);
    near(row_phase(sweep, start, 3.0 + 2.2, 0), 1.0);
    near(row_phase(sweep, start, 3.0 + 3.3, 0), 1.0 + 2.0 * 1.1 / 2.2);
    near(row_phase(sweep, start, 3.0 + 1.35, 1), 0.25);
    // A clock before the sweep is the start: 0.
    near(row_phase(sweep, start, 2.0, 0), 0.0);
    // The sweep at the opening: d is 0 for row 0, so twice the time since;
    // row 1 waits half a second.
    near(row_phase(2.0, 2.0, 2.5, 0), 1.0);
    near(row_phase(2.0, 2.0, 2.25, 1), 0.25);
}

#[test]
fn the_look_at_the_start_the_middle_and_the_end() {
    let l = Look::new(0.0);
    assert_eq!((l.keep, l.blue, l.slide), (1.0, 1.0, 640.0));
    near(l.dim, -0.25);
    let l = Look::new(0.5);
    near(l.keep, 0.75);
    near(l.blue, 0.34);
    near(l.dim, 0.125 - 0.25);
    near(l.slide, 320.0);
    let l = Look::new(1.0);
    assert_eq!((l.keep, l.blue, l.slide), (0.0, 1.0, 0.0));
    near(l.dim, 0.75);
}

#[test]
fn the_rings_grow_and_turn_by_row() {
    let look = Look::new(0.0);
    let r = ring(0, &look, 0.0);
    near(r.scale, 0.72);
    assert_eq!((r.angle0, r.angle1), (0.0, 0.0));
    near(r.alpha[0], 0.203_921_57);
    near(r.alpha[1], 0.266_666_67);
    near(ring(1, &look, 0.0).scale, 0.72);
    let look = Look::new(1.0);
    near(ring(0, &look, 0.0).scale, 2.4);
    near(ring(1, &look, 0.0).scale, 0.8);
    near(ring(2, &look, 0.0).scale, 0.48);
    // Row 2 at a phase of 1: three steps of 1.1, the stages turning
    // opposite ways at 2 pi / 15 and pi / 5.
    let r = ring(2, &Look::new(0.5), 1.0);
    near(r.angle0, 0.418_879_03 * 3.3);
    near(r.angle1, -0.628_318_55 * 3.3);
}

#[test]
fn a_turned_quad_samples_the_unit_square_turned_about_its_middle() {
    let uv = rotated_uv(0.0, 1.0);
    for (got, want) in uv.iter().zip([[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]) {
        near(got[0], want[0]);
        near(got[1], want[1]);
    }
    // A quarter turn: the top left corner's coordinate is the top right's.
    let uv = rotated_uv(std::f32::consts::FRAC_PI_2, 1.0);
    near(uv[0][0], 1.0);
    near(uv[0][1], 0.0);
    near(uv[2][0], 0.0);
    near(uv[2][1], 1.0);
    // The scale pulls the corners to the middle.
    let uv = rotated_uv(0.0, 0.5);
    near(uv[0][0], 0.25);
    near(uv[2][1], 0.75);
}

#[test]
fn the_packs_round_to_nearest_even_and_mask() {
    assert_eq!(pack_alpha(1.0), 0xff00_0000);
    assert_eq!(pack_alpha(0.0), 0);
    assert_eq!(pack_alpha(0.5), 0x8000_0000, "127.5 ties to 128");
    assert_eq!(pack_alpha(64.0 / 255.0), 0x4000_0000);
    assert_eq!(pack_argb(1.0, [1.0, 0.0, 0.5]), 0xffff_0080);
    assert_eq!(pack_argb(0.0, [0.0, 1.0, 0.0]), 0x0000_ff00);
}

/// The sweep's words are the definition `crates/formats/shaders` proves
/// draws grey plus blue (`loading_screen_sweep_adds_blue_to_a_grey_texel`).
#[test]
fn the_sweeps_words_are_the_guests() {
    let look = Look { fade: 0.5, keep: 0.75, blue: 1.0 - 64.0 / 255.0, dim: 0.5, slide: 320.0 };
    let w = sprite_words(1.0, [1.0, 1.0, 1.0], true, &look);
    assert_eq!((w[53], w[54]), (0x0001_1002, 1));
    assert_eq!(w[10], 0x4000_0000, "stage 0's c0.a is one minus the blue factor");
    assert_eq!(w[18], 0xff, "blue");
    assert_eq!((w[34], w[35]), (0x0820_0211, 0x0801_1811));
    assert_eq!((w[45], w[46]), (0x800, 0xcd));
    assert_eq!(w[11], 0xffff_ffff, "stage 1's c0: the tint and alpha");
    assert_eq!(w[43], 0x8000_0000, "the final constant's alpha");
    assert_eq!((w[8], w[9]), (0x0f11_0000, 0x0c0d_1d00));
    // Not the sweep: the final combiner and the stage's output differ.
    let w = sprite_words(1.0, [1.0, 1.0, 1.0], false, &look);
    assert_eq!((w[45], w[8], w[9]), (0, 0x0f20_0000, 0x0c0d_1d00));
    // The tint is its own bytes.
    let w = sprite_words(0.5, [0.25, 0.5, 1.0], false, &look);
    assert_eq!(w[11], 0x8040_80ff);
}

#[test]
fn the_other_draws_words_are_the_guests() {
    let w = logo_words(0.5);
    assert_eq!((w[53], w[54], w[10]), (0x0001_1001, 1, 0x8000_0000));
    assert_eq!((w[0], w[26], w[8], w[9], w[34]), (0x1811_0000, 0x80, 0x0818_0000, 0x1800, 0));
    let w = strip_words(1.0);
    assert_eq!((w[53], w[54], w[10]), (0x0001_1001, 1, 0xff00_0000));
    assert_eq!((w[0], w[26], w[34], w[45]), (0x1811_0000, 0x0001_0080, 0x0820_0000, 0x80));
    assert_eq!((w[8], w[9]), (0x0818_0000, 0x1800));
    let r = Ring { scale: 1.0, angle0: 0.0, angle1: 0.0, alpha: [1.5, 0.5] };
    let w = ring_words(&r);
    assert_eq!((w[53], w[54]), (0x0001_1002, 0x21));
    assert_eq!((w[10], w[18]), (0xff00_0000, 0x8000_0000), "clamped to 0..1");
    assert_eq!((w[34], w[45], w[8], w[9]), (0x0811_0912, 0xc00, 0xc, 0));
}

#[test]
fn a_sprite_with_no_rectangles_is_the_image_centred_and_moved() {
    let (src, dest) = sprite_rects([100.0, 40.0], None, None, 0);
    assert_eq!(src, [0.0, 100.0, 0.0, 40.0]);
    assert_eq!(dest, [270.0, 370.0, 220.0, 260.0]);
    let (_, dest) = sprite_rects([100.0, 40.0], None, None, -14);
    assert_eq!(dest, [270.0, 370.0, 206.0, 246.0]);
    // Rectangles given are kept.
    let r = [1.0, 2.0, 3.0, 4.0];
    assert_eq!(sprite_rects([9.0, 9.0], Some(r), Some(r), 5), (r, r));
}

#[test]
fn a_band_runs_the_canvas_wide_and_scrolls_with_the_clock() {
    let art = Art { tag: 7, images: vec![[100.0, 20.0]; 5] };
    let (corners, uv) = strip(0, &art, 0.0).unwrap();
    assert_eq!(corners, [[0.0, 182.0], [640.0, 182.0], [640.0, 202.0], [0.0, 202.0]]);
    assert_eq!(uv, [[0.0, 0.0], [6.4, 0.0], [6.4, 1.0], [0.0, 1.0]]);
    let (_, uv) = strip(0, &art, 100.0).unwrap();
    near(uv[0][0], -1.0);
    near(uv[1][0], 5.4);
    // Offset -19 puts a band's top 19 below the middle.
    let (corners, _) = strip(2, &art, 0.0).unwrap();
    assert_eq!((corners[0][1], corners[2][1]), (259.0, 279.0));
    assert!(strip(5, &art, 0.0).is_none());
}

fn art(tag: u32, images: usize) -> Art {
    Art { tag, images: vec![[256.0, 128.0]; images] }
}

fn bitmaps() -> Bitmaps {
    Bitmaps {
        background: Some(art(0xe001_0001, 1)),
        rings: Some(art(0xe001_0002, 2)),
        sweep: Some(art(0xe001_0005, 1)),
        logo: Some(art(0xe001_0003, 1)),
        strips: Some(art(0xe001_0004, 5)),
    }
}

#[test]
fn bitmap_helpers_submit_the_textures_from_the_screen_record() {
    let frame = Frame::new(0.5, [0.1, 0.2, 0.3], 12.0, [0.2, 0.4, 0.6]);
    let (background, foreground) = bitmap_passes(&frame, &bitmaps()).unwrap();
    assert_eq!(background.items.len(), 5);
    assert_eq!(foreground.items.len(), 6);
    let bitmap = |tag, image| Some(OverlayTexture::Bitmap { tag, image });
    for ring in &background.items[1..4] {
        assert_eq!(ring.shader_stages, [bitmap(0xe001_0002, 0), bitmap(0xe001_0002, 1), None, None]);
    }
    assert_eq!(background.items[4].shader_stages[0], bitmap(0xe001_0005, 0));
    assert_eq!(foreground.items[0].shader_stages, [bitmap(0xe001_0003, 0), None, None, None]);
    for (image, band) in foreground.items[1..].iter().enumerate() {
        assert_eq!(band.shader_stages[0], bitmap(0xe001_0004, image as u16));
    }
    assert!(foreground.items.iter().chain(&background.items).all(|item| item.kind == OverlayKind::Quad));
}

fn memory() -> FlatMemory {
    FlatMemory::new(0x0046_7000, LAST_FADE as usize + 4 - 0x0046_7000)
}

#[test]
fn nothing_draws_while_the_loading_byte_is_clear() {
    let mut mem = memory();
    mem.set_u32(PROGRESS, 0x1234).unwrap();
    draw(&mut mem).unwrap();
    assert_eq!(mem.u32(PROGRESS).unwrap(), 0x1234, "the state is left alone");
}

#[test]
fn the_end_zeroes_the_state_words_the_guest_does() {
    let mut mem = loaded();
    for at in STATE_WORDS {
        mem.set_u32(at, 0x0101_0101).unwrap();
    }
    mem.set_u32(0x0046_70e4, 0x7777).unwrap();
    mem.set_f32(LAST_FADE, 1.0).unwrap();
    finish(&mut mem).unwrap();
    for at in STATE_WORDS {
        assert_eq!(mem.u32(at).unwrap(), 0, "{at:#x}");
    }
    assert_eq!(mem.u8(ACTIVE).unwrap(), 0);
    assert_eq!(mem.u32(0x0046_70e4).unwrap(), 0x7777, "the next word is not the loading screen's");
    assert_eq!(mem.f32(LAST_FADE).unwrap(), 0.0);
}

/// A guest with the loading byte set, the screen record up and one loaded
/// bitmap (256 by 128, one image) every handle names.
fn loaded() -> FlatMemory {
    let mut mem = FlatMemory::new(0x0045_0000, 0x0012_0000);
    let (screen, table, data, images, tint) = (0x0050_0000, 0x0052_0000, 0x0053_0000, 0x0054_0000, 0x0055_0000);
    mem.set_u8(ACTIVE, 1).unwrap();
    mem.set_u32(SCREEN, screen).unwrap();
    for at in [BACKGROUND, SWEEP, RINGS, LOGO, STRIPS] {
        mem.set_u32(screen + at, 0).unwrap();
    }
    mem.set_u32(BITMAPS, table).unwrap();
    mem.set_u32(table + 8, data).unwrap();
    mem.set_u32(data + 0x44, 2).unwrap();
    mem.set_u32(data + 0x48, images).unwrap();
    for n in 0..2 {
        mem.set_u16(images + n * 0x74 + 4, 256).unwrap();
        mem.set_u16(images + n * 0x74 + 6, 128).unwrap();
    }
    mem.set_u32(TINT, tint).unwrap();
    mem.set_u16(0x0048_564c, 480).unwrap();
    mem.set_u16(0x0048_564e, 640).unwrap();
    mem
}

#[test]
fn a_screen_record_not_set_is_a_named_gap_not_a_silent_frame() {
    let mut mem = loaded();
    mem.set_u32(SCREEN, 0).unwrap();
    assert!(draw(&mut mem).unwrap());
    assert!(!crate::gap::once("loading: the screen record [0x00485a80] is not set"), "named");
    assert_eq!(mem.u8(ACTIVE).unwrap(), 1, "the state is left alone");
}

#[test]
fn a_pass_the_host_cannot_place_is_a_named_gap_not_a_panic() {
    // No host is installed in this binary's unit tests: the pass is not
    // placed, the cause is named, and the frame goes on.
    let mut mem = loaded();
    draw(&mut mem).unwrap();
    assert!(!crate::gap::once("loading screen: no overlay host"), "named");
    assert_eq!(mem.u8(STARTED).unwrap(), 0, "the first-frame byte is cleared as the guest does");
}

fn count(name: &str) -> u64 {
    counters().find(|(k, _)| k == name).unwrap_or_else(|| panic!("{name} is reported, zero or not")).1
}

#[test]
fn every_loading_counter_reaches_render_scene_zero_or_not_and_counts_each_path() {
    // `render.scene` chains `counters()`: every name is there before any frame.
    let names: Vec<_> = counters().map(|(k, _)| k).collect();
    assert_eq!(names.len(), NAMES.len());
    for want in ["native_ui_loading_outside_frames", "native_ui_loading_loop_frames", "native_ui_loading_frames"] {
        assert!(names.iter().any(|k| k == want), "{want}");
    }
    let (outside, loop_, frames, inactive) = (
        count("native_ui_loading_outside_frames"),
        count("native_ui_loading_loop_frames"),
        count("native_ui_loading_frames"),
        count("native_ui_loading_skipped_inactive"),
    );
    note_outside();
    note_loop();
    draw(&mut loaded()).unwrap();
    draw(&mut memory()).unwrap();
    assert!(count("native_ui_loading_outside_frames") > outside, "the outside view");
    assert!(count("native_ui_loading_loop_frames") > loop_, "the map load's loop view");
    assert!(count("native_ui_loading_frames") > frames, "a frame with the byte set");
    assert!(count("native_ui_loading_skipped_inactive") > inactive, "a frame with it clear");
}


#[test]
fn the_rasterizer_record_supplies_separate_ring_and_sweep_datums() {
    let mut mem = loaded();
    let screen = mem.u32(SCREEN).unwrap();
    let table = mem.u32(BITMAPS).unwrap();
    let data = mem.u32(table + 8).unwrap();
    // The retail ring call uses the handle saved from +0x2c; the
    // multiply fan uses the one saved from +0x24.
    mem.set_u32(screen + 0x24, 0xe333_0001).unwrap();
    mem.set_u32(screen + 0x2c, 0xe444_0002).unwrap();
    mem.set_u32(table + 0x10 + 8, data).unwrap();
    mem.set_u32(table + 0x20 + 8, data).unwrap();
    let art = read_bitmaps(&mem, screen);
    let (list, _) = bitmap_passes(&Frame::new(0.3, [0.0; 3], 1.0, [1.0; 3]), &art).unwrap();
    assert_eq!(list.items[1].shader_stages[1], Some(OverlayTexture::Bitmap { tag: 0xe444_0002, image: 1 }));
    assert_eq!(list.items[4].shader_stages[0], Some(OverlayTexture::Bitmap { tag: 0xe333_0001, image: 0 }));
}

#[test]
fn a_completed_progress_load_holds_the_view_until_the_timed_fade_expires() {
    let mut mem = loaded();
    const VALUE: u32 = 0x0052_f100;
    mem.set_u32(PROGRESS, VALUE).unwrap();
    mem.set_f32(VALUE, 1.0).unwrap();
    assert!(draw(&mut mem).unwrap());
    assert_eq!(mem.f32(LAST_FADE).unwrap(), 1.0);
    assert!(active(&mem).unwrap());

    mem.set_u32(PROGRESS, 0).unwrap();
    mem.set_f32(START, -4.0).unwrap();
    mem.set_f32(DURATION, 4.0).unwrap();
    assert!(!draw(&mut mem).unwrap());
    assert!(!active(&mem).unwrap());
}

#[test]
fn a_model_view_clips_bitmap_draws_and_clears_only_its_piece_of_the_target() {
    let frame = Frame::new(0.5, [0.1, 0.2, 0.3], 12.0, [0.2, 0.4, 0.6]);
    let art = bitmaps();
    let (background, foreground) = bitmap_passes(&frame, &art).unwrap();
    let rect = [40.0, 180.0, 48.0, 128.0];
    let clip = frame_scene::ClipRect { x: 40, y: 48, width: 140, height: 80 };
    for first in [true, false] {
        let plan = plan(&frame, &art, first, rect).unwrap();
        let target = &plan.offscreens[0];
        assert_eq!(target.clear, None);
        assert_eq!(target.items.items.len(), usize::from(first) + background.items.len() + 1);
        if first {
            let clear = &target.items.items[0];
            assert_eq!(clear.kind, frame_scene::OverlayKind::Fill);
            assert_eq!(clear.color_write, 0x0101_0101);
            assert!(target.items.vertices_of(clear).iter().all(|v| v.color == [0.0; 4]));
        }
        assert!(target.items.items.iter().all(|i| i.clip == clip));
        assert_eq!(plan.hold_of(&plan.items[0]), Some(BACK_BUFFER), "the back buffer is kept first");
        let copy = &plan.items[2];
        let positions: Vec<_> = plan.vertices_of(copy).iter().map(|v| v.position).collect();
        assert_eq!(positions, [[40.0, 48.0], [40.0, 128.0], [180.0, 128.0], [180.0, 48.0]]);
        assert_eq!(copy.clip, clip);
        for (source, drawn) in foreground.items.iter().zip(&plan.items[3..]) {
            assert_eq!(drawn.clip, clip);
            assert_eq!(drawn.material, source.material);
            assert_eq!(plan.vertices_of(drawn), foreground.vertices_of(source));
        }
    }
    assert!(plan(&frame, &art, true, [40.0, 40.0, 48.0, 128.0]).unwrap().is_empty());
}

#[test]
fn a_nested_scene_advances_the_same_loading_timer_and_releases_on_its_final_draw() {
    let mut mem = loaded();
    let rect = [48, 40, 128, 180];
    mem.set_u8(STARTED, 1).unwrap();
    mem.set_f32(START, 0.0).unwrap();
    mem.set_f32(DURATION, 4.0).unwrap();
    assert!(draw_side(&mut mem, rect));
    assert_eq!(mem.u8(STARTED).unwrap(), 0);
    mem.set_f32(START, -4.0).unwrap();
    assert!(!draw_side(&mut mem, rect));
    assert!(!active(&mem).unwrap());
}

/// The end of a load fades the screen through the share alone: retail has
/// no other fade-out (`0x28980` and `0x28950`, the only writers of the
/// timed length `0x4670e0`, store 0). Over a two-second ramp to 1 at 30
/// frames a second, `0x288e0` lags the share, the wordmark, bands and
/// spinners fade by `1 - f^2`, the background dims to a quarter once
/// `f^3` passes 0.25, and a share of 0.999 drops the factor to 1 at once.
#[test]
fn the_end_of_a_load_fades_the_screen_out_over_the_share() {
    let mut timers = Timers::default();
    let mut curve = Vec::new();
    for n in 1..=61u32 {
        let share = (n as f32 / 60.0).min(1.0);
        let look = Look::new(timers.fade_in(share, 0.0));
        let words = sprite_words(1.0, [1.0; 3], false, &look);
        curve.push((look.fade, look.keep, words[43], logo_words(look.keep)[10]));
    }
    let at = |n: usize| curve[n - 1];
    for (n, fade, keep) in [
        (1, 0.001_333, 0.999_998),
        (15, 0.113_207, 0.987_184),
        (30, 0.324_044, 0.894_996),
        (45, 0.562_831, 0.683_221),
        (59, 0.793_066, 0.371_046),
    ] {
        let (f, k, _, _) = at(n);
        assert!((f - fade).abs() < 1e-4, "frame {n}: fade {f}");
        assert!((k - keep).abs() < 1e-4, "frame {n}: keep {k}");
    }
    // The background keeps its full scale while f^3 is under 0.25.
    assert_eq!(at(45).2, 0xff00_0000);
    // Frame 59: 1 - (0.793^3 - 0.25) = 0.7512, 191.6 of 255.
    assert_eq!(at(59).2, 0xc000_0000);
    // The share's last step: everything but the dimmed background is gone.
    for n in [60, 61] {
        let (f, k, background, logo) = at(n);
        assert_eq!((f, k, logo), (1.0, 0.0, 0), "frame {n}");
        assert_eq!(background, pack_alpha(0.25), "frame {n}");
    }
    assert_eq!(ring(0, &Look::new(1.0), 0.0).alpha, [0.0, 0.0]);
    // No timed fade follows: a progress pointer keeps the screen until the
    // widget's close (`0x2c52e2`, `0x28950`).
    let mut mem = loaded();
    const VALUE: u32 = 0x0052_f100;
    mem.set_u32(PROGRESS, VALUE).unwrap();
    mem.set_f32(VALUE, 1.0).unwrap();
    for _ in 0..90 {
        assert!(draw(&mut mem).unwrap());
    }
    assert!(active(&mem).unwrap());
}

#[test]
fn the_first_frame_line_names_why_an_intro_is_or_is_not_up() {
    let mut m = FlatMemory::new(0x0045_0000, 0x0012_0000);
    m.set_u8(INTRO_PENDING, 1).unwrap();
    assert!(first_frame_line(&m, "outside view").contains("not initialised"));
    m.set_u8(MOVIE_WRAPPER, 1).unwrap();
    assert!(first_frame_line(&m, "loop view").contains("intro pending, no movie yet"));
    m.set_u8(INTRO_PENDING, 0).unwrap();
    assert!(first_frame_line(&m, "loop view").contains("did not start one"));
    m.set_u32(MOVIE_HANDLE, 0x1234).unwrap();
    let line = first_frame_line(&m, "outside view");
    assert!(line.contains("movie_live=true"), "{line}");
}
