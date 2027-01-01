//! The host builtins that drive the renderer (`hs::HOST_BUILTINS`;
//! docs/formats/hs/haloscript.md, "Host builtins"): `sun_set`, `sun_sweep`,
//! `sun_strength`, `sun_reset`, `time_of_day_set`, `time_of_day_speed`,
//! `time_of_day_fade`, `time_of_day_get`, `cloud_cover_set`,
//! `cloud_cover_fade`, `render_exposure`, `render_exposure_fade_out`,
//! `film_lights_set`, `film_light_keep` and `film_light_add`. They have no evaluator in the guest, so
//! the VM runs them here, bound by name as `sim_script::Native`s
//! ([`natives`]), never through the engine adapter.
//!
//! The engine has no render dependency. Each call becomes a [`SunCall`]
//! handed to the hook the game installs ([`set_sun_hook`]), which drives
//! `native_render::sun_live`. A call never touches sim state: it answers
//! void and changes nothing the sim reads or hashes. With no hook
//! installed, a call does nothing and is logged once.
//!
//! `time_of_day_get` answers a real, so it asks a second hook
//! ([`set_time_hook`]) for the clock hour: -1 when no time is set or no hook
//! is installed (logged once).
use hs::vm::Cell;
use sim_script::{Native, Natives};
use std::sync::Mutex;

/// A sun call, in the script's units: degrees and seconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SunCall {
    /// `(sun_set <yaw> <pitch>)`.
    Set { yaw: f32, pitch: f32 },
    /// `(sun_sweep <from_yaw> <to_yaw> <seconds>)`.
    Sweep { from: f32, to: f32, seconds: f32 },
    /// `(sun_strength <scale>)`.
    Strength(f32),
    /// `(sun_reset)`.
    Reset,
    /// `(time_of_day_set <hours>)`.
    TimeSet(f32),
    /// `(time_of_day_speed <hours_per_second>)`.
    TimeSpeed(f32),
    /// `(time_of_day_fade <hours> <seconds>)`.
    TimeFade { hours: f32, seconds: f32 },
    /// `(cloud_cover_set <coverage>)`.
    CoverSet(f32),
    /// `(cloud_cover_fade <coverage> <seconds>)`.
    CoverFade { coverage: f32, seconds: f32 },
    /// `(render_exposure <stops> <seconds>)`.
    Exposure { stops: f32, seconds: f32 },
    /// `(render_exposure_fade_out <seconds>)`.
    ExposureRelease(f32),
    /// `(film_lights_set <darker>)`.
    FilmLights(f32),
    /// `(film_light_keep <object> <share>)`.
    FilmKeep { object: u32, share: f32 },
    /// `(film_light_add <object> <x> <y> <z> <red> <green> <blue>)`.
    FilmLamp { object: u32, toward: [f32; 3], color: [f32; 3] },
}

/// What the game installs to answer a [`SunCall`].
pub type SunHook = fn(SunCall);

/// What the game installs to answer `(time_of_day_get)`: the clock hour,
/// `None` with no time set.
pub type TimeHook = fn() -> Option<f32>;

static TIME_HOOK: Mutex<Option<TimeHook>> = Mutex::new(None);

/// Installs the hook that answers `time_of_day_get`, replacing any before it.
pub fn set_time_hook(hook: TimeHook) {
    *TIME_HOOK.lock().unwrap_or_else(|e| e.into_inner()) = Some(hook);
}

/// The clock hour for `time_of_day_get`: -1 with no time set or no hook.
fn time_now() -> f32 {
    let hook = *TIME_HOOK.lock().unwrap_or_else(|e| e.into_inner());
    match hook {
        Some(hook) => hook().unwrap_or(-1.0),
        None => {
            logging::log_once!(
                warn,
                target: "hs",
                key: "time-hook",
                "a script called time_of_day_get but no render hook is installed; answered -1"
            );
            -1.0
        }
    }
}

static HOOK: Mutex<Option<SunHook>> = Mutex::new(None);

/// Installs the hook that answers the sun calls, replacing any before it.
pub fn set_sun_hook(hook: SunHook) {
    *HOOK.lock().unwrap_or_else(|e| e.into_inner()) = Some(hook);
}

fn dispatch(call: SunCall) {
    let hook = *HOOK.lock().unwrap_or_else(|e| e.into_inner());
    match hook {
        Some(hook) => hook(call),
        None => logging::log_once!(
            warn,
            target: "hs",
            key: "sun-hook",
            "a script called a sun builtin ({call:?}) but no render hook is installed; ignored"
        ),
    }
}

/// The Rust bodies of the host builtins, for [`Natives::bind`] by name.
pub fn natives() -> Natives {
    Natives::new()
        .with(Native::new("sun_set", |_, c| {
            dispatch(SunCall::Set { yaw: c.arguments[0].real(), pitch: c.arguments[1].real() });
            Ok(Cell::ZERO)
        }))
        .with(Native::new("sun_sweep", |_, c| {
            dispatch(SunCall::Sweep {
                from: c.arguments[0].real(),
                to: c.arguments[1].real(),
                seconds: c.arguments[2].real(),
            });
            Ok(Cell::ZERO)
        }))
        .with(Native::new("sun_strength", |_, c| {
            dispatch(SunCall::Strength(c.arguments[0].real()));
            Ok(Cell::ZERO)
        }))
        .with(Native::new("sun_reset", |_, _| {
            dispatch(SunCall::Reset);
            Ok(Cell::ZERO)
        }))
        .with(Native::new("time_of_day_set", |_, c| {
            dispatch(SunCall::TimeSet(c.arguments[0].real()));
            Ok(Cell::ZERO)
        }))
        .with(Native::new("time_of_day_speed", |_, c| {
            dispatch(SunCall::TimeSpeed(c.arguments[0].real()));
            Ok(Cell::ZERO)
        }))
        .with(Native::new("time_of_day_fade", |_, c| {
            dispatch(SunCall::TimeFade { hours: c.arguments[0].real(), seconds: c.arguments[1].real() });
            Ok(Cell::ZERO)
        }))
        .with(Native::new("cloud_cover_set", |_, c| {
            dispatch(SunCall::CoverSet(c.arguments[0].real()));
            Ok(Cell::ZERO)
        }))
        .with(Native::new("cloud_cover_fade", |_, c| {
            dispatch(SunCall::CoverFade { coverage: c.arguments[0].real(), seconds: c.arguments[1].real() });
            Ok(Cell::ZERO)
        }))
        .with(Native::new("render_exposure", |_, c| {
            dispatch(SunCall::Exposure { stops: c.arguments[0].real(), seconds: c.arguments[1].real() });
            Ok(Cell::ZERO)
        }))
        .with(Native::new("render_exposure_fade_out", |_, c| {
            dispatch(SunCall::ExposureRelease(c.arguments[0].real()));
            Ok(Cell::ZERO)
        }))
        .with(Native::new("film_lights_set", |_, c| {
            dispatch(SunCall::FilmLights(c.arguments[0].real()));
            Ok(Cell::ZERO)
        }))
        .with(Native::new("film_light_keep", |_, c| {
            dispatch(SunCall::FilmKeep { object: c.arguments[0].0, share: c.arguments[1].real() });
            Ok(Cell::ZERO)
        }))
        .with(Native::new("film_light_add", |_, c| {
            let three = |at: usize| std::array::from_fn(|i| c.arguments[at + i].real());
            dispatch(SunCall::FilmLamp { object: c.arguments[0].0, toward: three(1), color: three(4) });
            Ok(Cell::ZERO)
        }))
        .with(Native::new("time_of_day_get", |_, _| Ok(Cell::from_real(time_now()))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use hs::fixture::{Exe, Tables};
    use hs::vm::mock::{Policy, RecordingEngine};
    use hs::vm::VmImage;
    use hs::{HOST_BUILTINS, RETAIL_BUILTINS};
    use sim_script::{ScriptRuntime, Shared};

    const VOID: u16 = 4;
    const REAL: u16 = 6;
    const OBJECT: u16 = 50;

    static SEEN: Mutex<Vec<SunCall>> = Mutex::new(Vec::new());
    /// The hook is process-wide: the tests that use it take turns.
    static TURN: Mutex<()> = Mutex::new(());

    fn record(call: SunCall) {
        SEEN.lock().unwrap().push(call);
    }

    fn real(t: &mut Tables, v: f32) -> hs::Datum {
        t.value(REAL, v.to_bits())
    }

    /// Four startup scripts, one per host builtin, with these arguments.
    fn run() {
        let mut catalog = Exe::default().catalog().with_host_builtins();
        let index = |name: &str| {
            (RETAIL_BUILTINS + HOST_BUILTINS.iter().position(|h| h.name == name).unwrap()) as u16
        };
        let mut t = Tables::new();
        let (a, b) = (real(&mut t, 90.0), real(&mut t, 30.0));
        let set = t.call(index("sun_set"), "sun_set", VOID, &[a, b]);
        t.script("set", 0, VOID, set);
        let (a, b, c) = (real(&mut t, 0.0), real(&mut t, 180.0), real(&mut t, 12.5));
        let sweep = t.call(index("sun_sweep"), "sun_sweep", VOID, &[a, b, c]);
        t.script("sweep", 0, VOID, sweep);
        let a = real(&mut t, 0.25);
        let strength = t.call(index("sun_strength"), "sun_strength", VOID, &[a]);
        t.script("strength", 0, VOID, strength);
        let reset = t.call(index("sun_reset"), "sun_reset", VOID, &[]);
        t.script("reset", 0, VOID, reset);
        let a = real(&mut t, 6.5);
        let tset = t.call(index("time_of_day_set"), "time_of_day_set", VOID, &[a]);
        t.script("tset", 0, VOID, tset);
        let a = real(&mut t, 0.25);
        let tspeed = t.call(index("time_of_day_speed"), "time_of_day_speed", VOID, &[a]);
        t.script("tspeed", 0, VOID, tspeed);
        let (a, b) = (real(&mut t, 18.0), real(&mut t, 20.0));
        let tfade = t.call(index("time_of_day_fade"), "time_of_day_fade", VOID, &[a, b]);
        t.script("tfade", 0, VOID, tfade);
        let tget = t.call(index("time_of_day_get"), "time_of_day_get", REAL, &[]);
        t.script("tget", 0, REAL, tget);
        let a = real(&mut t, 0.4);
        let cset = t.call(index("cloud_cover_set"), "cloud_cover_set", VOID, &[a]);
        t.script("cset", 0, VOID, cset);
        let (a, b) = (real(&mut t, 0.9), real(&mut t, 10.0));
        let cfade = t.call(index("cloud_cover_fade"), "cloud_cover_fade", VOID, &[a, b]);
        t.script("cfade", 0, VOID, cfade);
        let (a, b) = (real(&mut t, -0.7), real(&mut t, 1.2));
        let eset = t.call(index("render_exposure"), "render_exposure", VOID, &[a, b]);
        t.script("eset", 0, VOID, eset);
        let a = real(&mut t, 0.5);
        let eback = t.call(index("render_exposure_fade_out"), "render_exposure_fade_out", VOID, &[a]);
        t.script("eback", 0, VOID, eback);
        let a = real(&mut t, 2.4);
        let lights = t.call(index("film_lights_set"), "film_lights_set", VOID, &[a]);
        t.script("lights", 0, VOID, lights);
        let (a, b) = (t.literal(OBJECT, "chief", 0xe001_0002), real(&mut t, 0.1));
        let keep = t.call(index("film_light_keep"), "film_light_keep", VOID, &[a, b]);
        t.script("keep", 0, VOID, keep);
        let object = t.literal(OBJECT, "chief", 0xe001_0002);
        let side = [0.0, 0.6, 0.8, 1.0, 0.5, 0.25].map(|v| real(&mut t, v));
        let all: Vec<_> = [object].into_iter().chain(side).collect();
        let lamp = t.call(index("film_light_add"), "film_light_add", VOID, &all);
        t.script("lamp", 0, VOID, lamp);
        let scenario = t.scenario();
        catalog.observe(&scenario).unwrap();
        let image = VmImage::without_stubs();
        let mut rt = ScriptRuntime::new(&scenario, &catalog, &image, Shared::default()).unwrap();
        assert!(natives().bind(&mut rt.vm, &catalog).is_empty());
        let mut engine = RecordingEngine::new(Policy::Neutral);
        rt.initialize(&mut engine).unwrap();
        rt.update(&mut engine).unwrap();
        assert!(engine.counts.is_empty(), "the engine adapter was not called");
        assert!(rt.take_faults().is_empty());
    }

    #[test]
    fn each_sun_call_reaches_the_hook_with_its_values() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        SEEN.lock().unwrap().clear();
        set_sun_hook(record);
        run();
        let mut seen = SEEN.lock().unwrap().clone();
        let want = [
            SunCall::Set { yaw: 90.0, pitch: 30.0 },
            SunCall::Sweep { from: 0.0, to: 180.0, seconds: 12.5 },
            SunCall::Strength(0.25),
            SunCall::Reset,
            SunCall::TimeSet(6.5),
            SunCall::TimeSpeed(0.25),
            SunCall::TimeFade { hours: 18.0, seconds: 20.0 },
            SunCall::CoverSet(0.4),
            SunCall::CoverFade { coverage: 0.9, seconds: 10.0 },
            SunCall::Exposure { stops: -0.7, seconds: 1.2 },
            SunCall::ExposureRelease(0.5),
            SunCall::FilmLights(2.4),
            SunCall::FilmKeep { object: 0xe001_0002, share: 0.1 },
            SunCall::FilmLamp { object: 0xe001_0002, toward: [0.0, 0.6, 0.8], color: [1.0, 0.5, 0.25] },
        ];
        assert_eq!(seen.len(), want.len());
        for w in want {
            let at = seen.iter().position(|s| *s == w).unwrap_or_else(|| panic!("{w:?} not seen"));
            seen.remove(at);
        }
    }

    #[test]
    fn time_of_day_get_answers_the_hour_or_minus_one() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        *TIME_HOOK.lock().unwrap() = None;
        assert_eq!(time_now(), -1.0, "no hook");
        set_time_hook(|| Some(7.5));
        assert_eq!(time_now(), 7.5);
        set_time_hook(|| None);
        assert_eq!(time_now(), -1.0, "no time set");
        *TIME_HOOK.lock().unwrap() = None;
    }

    #[test]
    fn a_call_with_no_hook_is_a_no_op() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        *HOOK.lock().unwrap() = None;
        SEEN.lock().unwrap().clear();
        run();
        assert!(SEEN.lock().unwrap().is_empty());
    }
}
