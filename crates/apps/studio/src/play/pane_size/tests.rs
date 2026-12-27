use serde_json::{Value, json};

use super::*;

#[derive(Default)]
struct Calls(Vec<(String, Value)>);

impl Link for Calls {
    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.0.push((method.into(), params));
        Ok(Value::Null)
    }
}

#[test]
#[cfg(any(target_os = "macos", windows))]
fn world_camera_overscan_control_preserves_the_unrounded_pane_and_lens() {
    let mut fit = Fit::default();
    assert_eq!(fit.launch_size([939, 598]), [1034, 658]);
    fit.unpadded = true;
    fit.forget();
    assert_eq!(fit.initial_scale(), None);
    assert_eq!(fit.launch_size([939, 598]), [939, 598]);
}

#[test]
fn a_matching_launch_skips_only_the_initial_resize() {
    let t = Instant::now();
    let mut fit = Fit::default();
    let mut game = Calls::default();
    fit.want(Some([1280, 720]), t);
    fit.initial_frame(1, [1280, 720]);
    assert_eq!(fit.step(&mut game, 1, t + SETTLE), Ok(false));
    fit.want(Some([1440, 900]), t + SETTLE);
    assert_eq!(fit.step(&mut game, 1, t + 2 * SETTLE), Ok(true));
    // The pane went back before the 1440-wide frame arrived.
    fit.want(Some([1280, 720]), t + 2 * SETTLE);
    fit.initial_frame(1, [1280, 720]);
    assert_eq!(fit.step(&mut game, 1, t + 3 * SETTLE), Ok(true));
    fit.initial_frame(2, [2560, 1440]);
    assert_eq!(fit.step(&mut game, 2, t + 4 * SETTLE), Ok(true));
}

#[test]
fn the_game_is_asked_once_the_size_has_held() {
    let t0 = Instant::now();
    let mut fit = Fit::default();
    let mut game = Calls::default();
    fit.want(Some([900, 500]), t0);
    assert_eq!(fit.step(&mut game, 1, t0), Ok(false), "not yet");
    // A drag changes it every frame: nothing is sent while it moves.
    for (i, w) in [910, 930, 960].into_iter().enumerate() {
        let t = t0 + Duration::from_millis(100 * (i as u64 + 1));
        fit.want(Some([w, 500]), t);
        assert_eq!(fit.step(&mut game, 1, t), Ok(false));
    }
    let settled = t0 + Duration::from_millis(300) + SETTLE;
    assert_eq!(fit.step(&mut game, 1, settled), Ok(true));
    assert_eq!(game.0, [("host.window.resize".to_owned(), json!({"width": 960, "height": 500}))]);
    // The same size is not asked again; a new game is.
    assert_eq!(fit.step(&mut game, 1, settled + SETTLE), Ok(false));
    assert_eq!(fit.step(&mut game, 2, settled + SETTLE), Ok(true));
    fit.forget();
    assert_eq!(fit.step(&mut game, 2, settled + SETTLE), Ok(true));
}

#[test]
fn a_size_the_window_cannot_take_is_clamped() {
    let t0 = Instant::now();
    let mut fit = Fit::default();
    fit.want(Some([10, 99_999]), t0);
    assert_eq!(fit.due(1, t0 + SETTLE), Some([MIN_SIDE, MAX_SIDE]));
    fit.want(None, t0);
    assert_eq!(fit.due(1, t0 + SETTLE * 2), None, "no picture drawn, nothing to ask for");
}

#[test]
fn a_frame_of_another_shape_is_letterboxed_never_stretched() {
    for avail in [[800.0, 800.0], [400.0, 900.0], [1600.0, 300.0]] {
        let [w, h] = letterbox(avail, [1280, 624]);
        assert!((w / h - 1280.0 / 624.0).abs() < 1e-3, "{avail:?} -> {w}x{h}");
        assert!(w <= avail[0] + 0.5 && h <= avail[1] + 0.5, "{avail:?} -> {w}x{h}");
    }
    // Exactly the pane's shape: it fills.
    assert_eq!(letterbox([1280.0, 624.0], [1280, 624]), [1280.0, 624.0]);
}

/// A frame fills the pane with square pixels: the part shown has the
/// pane's aspect, whatever the frame's, and a frame of the pane's shape is
/// shown whole. The owner's wide pane (2752 by 1276) and a narrow one.
#[test]
fn a_frame_fills_the_pane_with_square_pixels_at_any_shape() {
    for pane in [[2752.0f32, 1276.0], [700.0, 1276.0], [1376.0, 638.0], [800.0, 800.0]] {
        for frame in [[2752u32, 1276], [640, 480], [1920, 1080], [700, 1276]] {
            let [u0, v0, u1, v1] = cover(pane, frame);
            assert!(u0 >= 0.0 && v0 >= 0.0 && u1 <= 1.0 && v1 <= 1.0, "{pane:?} {frame:?}");
            let shown = [(u1 - u0) * frame[0] as f32, (v1 - v0) * frame[1] as f32];
            // The part shown, drawn into the pane: one pixel scale for
            // both axes.
            let (sx, sy) = (pane[0] / shown[0], pane[1] / shown[1]);
            assert!((sx / sy - 1.0).abs() < 1e-3, "{pane:?} {frame:?}: {sx} x {sy}");
        }
    }
    assert_eq!(cover([2752.0, 1276.0], [2752, 1276]), [0.0, 0.0, 1.0, 1.0]);
    assert_eq!(cover([700.0, 1276.0], [700, 1276]), [0.0, 0.0, 1.0, 1.0]);
}

/// A pane that is not 4:3 is asked of the game at its own size, so the
/// frame that comes back has the pane's aspect and fills it whole; the 4:3
/// frame still on screen until then fills it cropped, never stretched.
#[test]
fn a_wide_pane_gets_a_frame_of_its_own_aspect() {
    for pane in [[2752u32, 1276], [700, 1276]] {
        let t0 = Instant::now();
        let mut fit = Fit::default();
        let mut game = Calls::default();
        fit.want(Some(pane), t0);
        assert_eq!(fit.step(&mut game, 1, t0 + SETTLE), Ok(true));
        assert_eq!(game.0[0].1, json!({"width": pane[0], "height": pane[1]}));
        let new = Drawn::of(pane, pane);
        assert!(new.fits(), "{new:?}");
        assert_eq!(new.json()["cropped"], false);
        let old = Drawn::of(pane, [640, 480]);
        assert_eq!(old.json()["cropped"], true);
        let aspect = old.shown[0] as f64 / old.shown[1] as f64;
        let want = pane[0] as f64 / pane[1] as f64;
        assert!((aspect - want).abs() < 0.02, "the old frame is cropped to the pane's shape: {old:?}");
    }
}
