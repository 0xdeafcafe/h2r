//! The host builtins that drive the renderer (`hs::HOST_BUILTINS`;
//! docs/formats/hs/haloscript.md, "Host builtins"): `sun_set`, `sun_sweep`,
//! `sun_strength` and `sun_reset`. They have no evaluator in the guest, so
//! the VM runs them here, bound by name as `sim_script::Native`s
//! ([`natives`]), never through the engine adapter.
//!
//! The engine has no render dependency. Each call becomes a [`SunCall`]
//! handed to the hook the game installs ([`set_sun_hook`]), which drives
//! `native_render::sun_live`. A call never touches sim state: it answers
//! void and changes nothing the sim reads or hashes. With no hook
//! installed, a call does nothing and is logged once.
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
}

/// What the game installs to answer a [`SunCall`].
pub type SunHook = fn(SunCall);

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
        ];
        assert_eq!(seen.len(), want.len());
        for w in want {
            let at = seen.iter().position(|s| *s == w).unwrap_or_else(|| panic!("{w:?} not seen"));
            seen.remove(at);
        }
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
