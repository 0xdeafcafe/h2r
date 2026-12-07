//! `env.get` and `env.set` (docs/apps/studio/light-lens.md, "Environment")
//! over the invented tree of `bench_tests`, with a stubbed game: what the
//! link published and the parameters the game listed.

use super::bench_tests::ready;
use super::*;
use crate::app::environment::{PERIOD_PARAM, START_PARAM};
use crate::play::engine::{self, Ask, Lighting};

fn row(name: &str, value: f64) -> Value {
    json!({"name": name, "value": value, "default": value, "about": "", "set": false})
}

/// No game: a read answers, a change is refused unless it is only saved,
/// and the save is read back.
#[test]
fn without_a_game_env_reads_refuses_changes_and_saves_only() {
    let t = Temp::new("env-no-game");
    let (mut app, mut api) = ready(&t);

    let v = call(&mut api, &mut app, m::ENV_GET, json!({}));
    assert_eq!(v["map"], "example");
    assert_eq!(v["paired"], false);
    assert_eq!(v["saved"], Value::Null);
    assert_eq!(v["draft"]["cycle"], "static");
    assert_eq!(v["presets"].as_array().unwrap().len(), 4);

    for change in [json!({"time": 18.0}), json!({"cycle": "cycle"}), json!({"strength": 1.2})] {
        assert_eq!(code_of(api.call(&mut app, m::ENV_SET, change.clone())), code::REFUSED, "{change}");
    }
    assert_eq!(call(&mut api, &mut app, m::ENV_GET, json!({}))["draft"]["hour"], Value::Null, "a refusal changes nothing");

    let v = call(&mut api, &mut app, m::ENV_SET, json!({"cycle": "cycle", "period_minutes": 30.0, "time": 5.5, "save": true}));
    assert_eq!(v["sent"], Value::Null);
    assert!(v["saved_to"].as_str().unwrap().ends_with("example.json"), "{v}");
    assert_eq!(v["saved"]["cycle"], "cycle");
    assert_eq!(v["saved"]["start_hour"], 5.5);
    assert_eq!(v["dirty"], false);

    // Read again by a fresh section: the store has it.
    app.pairing.environment = Default::default();
    let v = call(&mut api, &mut app, m::ENV_GET, json!({}));
    assert_eq!(v["draft"]["period_minutes"], 30.0);

    for bad in [json!({"time": 25.0, "save": true}), json!({"cycle": "spin", "save": true}), json!({"strength": 9, "save": true})] {
        assert_eq!(code_of(api.call(&mut app, m::ENV_SET, bad.clone())), code::INVALID_PARAMS, "{bad}");
    }
}

/// A game: a static hour is the Sun strip's pose under Lighting Dynamic, a
/// cycle is the two params, a scripted map refuses a time, and a game with
/// no cycle param refuses a cycle.
#[test]
fn with_a_game_env_sets_the_sun_and_the_cycle() {
    let t = Temp::new("env-game");
    let (mut app, mut api) = ready(&t);
    app.pairing.published = Some(json!({"map": "maps/Example.map"}));
    app.pairing.engine.params = Some(engine::params_of(&json!({"params": [row("sun.yaw", f64::NAN)]})));

    assert_eq!(code_of(api.call(&mut app, m::ENV_SET, json!({"cycle": "cycle"}))), code::REFUSED, "no cycle param");

    let v = call(&mut api, &mut app, m::ENV_SET, json!({"time": 12.0}));
    assert_eq!(v["sent"]["lighting"], "dynamic");
    assert_eq!(app.pairing.engine.lighting, Some(Lighting::Dynamic));
    let sun = app.pairing.engine.sun.take().unwrap();
    assert!((sun["yaw"].as_f64().unwrap() - 90.0).abs() < 1e-3 && (sun["pitch"].as_f64().unwrap() - 90.0).abs() < 1e-3, "{sun}");
    assert_eq!(v["clock"], "12:00");

    app.pairing.engine.params =
        Some(engine::params_of(&json!({"params": [row(PERIOD_PARAM, 0.0), row(START_PARAM, 12.0)]})));
    app.pairing.engine.asks.clear();
    let v = call(&mut api, &mut app, m::ENV_SET, json!({"cycle": "cycle", "period_minutes": 20.0, "start_hour": 6.0}));
    assert_eq!(v["draft"]["cycle"], "cycle");
    assert_eq!(
        app.pairing.engine.asks,
        [
            Ask::Param { name: START_PARAM.into(), value: json!(6.0) },
            Ask::Param { name: PERIOD_PARAM.into(), value: json!(crate::app::environment::speed_of(20.0)) },
        ]
    );

    app.pairing.engine.asks.clear();
    call(&mut api, &mut app, m::ENV_SET, json!({"cycle": "scripted"}));
    assert_eq!(app.pairing.engine.asks, [Ask::Param { name: PERIOD_PARAM.into(), value: Value::Null }]);
    assert_eq!(code_of(api.call(&mut app, m::ENV_SET, json!({"time": 9.0}))), code::REFUSED);
}
