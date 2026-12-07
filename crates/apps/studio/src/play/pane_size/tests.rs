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

/// A pane that is not 4:3 is asked of the game at its own size, so the
/// frame that comes back has the pane's aspect and fills it; the 4:3 frame
/// still on screen until then is letterboxed at 4:3.
#[test]
fn a_wide_pane_gets_a_frame_of_its_own_aspect() {
    let t0 = Instant::now();
    let mut fit = Fit::default();
    let mut game = Calls::default();
    fit.want(Some([1600, 600]), t0);
    assert_eq!(fit.step(&mut game, 1, t0 + SETTLE), Ok(true));
    assert_eq!(game.0[0].1, json!({"width": 1600, "height": 600}));
    let new = Drawn::of([1600, 600], [1600, 600]);
    assert!(new.fits(), "{new:?}");
    assert_eq!(new.json()["letterboxed"], false);
    let old = Drawn::of([1600, 600], [640, 480]);
    assert_eq!(old.shown, [800, 600], "the old frame keeps 4:3");
    assert_eq!(old.json()["letterboxed"], true);
    assert!((old.json()["frame_aspect"].as_f64().unwrap() - 4.0 / 3.0).abs() < 1e-9);
}
