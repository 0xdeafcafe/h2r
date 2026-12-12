//! `physics.inspect` (docs/apps/studio/physics-lab.md): the physics
//! inspector's selection, listing, samples and events, the same state its
//! panel shows (`app::physics_lab`). The calls go out at the next frame, so
//! the answer is what was last read; a call keeps the game being read for
//! a few seconds.

use std::time::Instant;

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::physics_lab::{LEASE, MAX_SAMPLES, Subject, frame_cursor};

const INSPECT: MethodDef = def(
    m::PHYSICS_INSPECT,
    "The live physics inspector (docs/apps/studio/physics-lab.md): the paired game's rigid bodies and projectiles, and the followed one's samples and events. `object` (an object id) or `entity` (a body's address from `bodies`) follows it, dropping the last one's history; `deselect` follows nothing; `focus` lists bodies within `radius` of that object (`\"\"`: all of them); `clear` drops samples and events; `history` is how many samples to answer (default 30). Each call keeps the game being read for 10 s (`stop` ends that); calls go out at the next frame, so read again until `pending` settles. Events say what differed between two readings, never why. `sample` (`previous`, `next`, `latest`) or `index` (0 is the oldest kept) pins the shown sample (`cursor`) without moving the game's time; `frame` points the World's camera at it. They do not go with a new selection, `deselect` or `clear`, and are REFUSED with no sample (`frame` also with another level open). REFUSED with no game in a level for a selection; INVALID_PARAMS for two selections, a radius not above 0 or past 1000, or history past 600",
    r#"{"object?":"string","entity?":"string","deselect?":"boolean","focus?":"string","radius?":"number","history?":"integer","clear?":"boolean","stop?":"boolean","sample?":"previous|next|latest","index?":"integer","frame?":"boolean"}"#,
    r#"{"live":"boolean","map":"string|null","open":"boolean","selected":"{object,entity,name,gone}|null","focus":"string","radius":"number","total_bodies":"integer","more":"boolean","bodies":"[object]","projectiles":"[object]","samples":"[object]","sample_count":"integer","cursor":"{index,following,sample}|null","events":"[{tick,kind,text}]","pending":"boolean","note":"string|null","lease_s":"integer"}"#,
    r#"{"history":10}"#,
);

pub struct PhysicsLabApi;

impl Provider for PhysicsLabApi {
    fn methods(&self) -> Vec<MethodDef> {
        vec![INSPECT]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        (method == m::PHYSICS_INSPECT).then(|| inspect(app, &P(params)))
    }
}

fn flag(p: &P, key: &str) -> Result<bool, agent_proto::RpcError> {
    match p.0.get(key) {
        None | Some(Value::Null) => Ok(false),
        Some(_) => p.bool(key),
    }
}

fn inspect(app: &mut App, p: &P) -> Reply {
    let invalid = |why: &str| err(code::INVALID_PARAMS, why);
    // Every param is checked before any of them acts.
    let object = p.opt_str("object")?;
    let entity = p.opt_str("entity")?;
    let deselect = flag(p, "deselect")?;
    let clear = flag(p, "clear")?;
    let stop = flag(p, "stop")?;
    let focus = p.opt_str("focus")?;
    let radius = p.opt_f32("radius")?;
    let history = p.opt_usize("history")?.unwrap_or(30);
    let frame = flag(p, "frame")?;
    let sample = p.opt_str("sample")?;
    let index = p.opt_usize("index")?;
    if sample.is_some_and(|s| !["previous", "next", "latest"].contains(&s)) {
        return Err(invalid("sample is previous, next or latest"));
    }
    if sample.is_some() && index.is_some() {
        return Err(invalid("give one of sample or index"));
    }
    let scrubs = sample.is_some() || index.is_some() || frame;
    if scrubs && (object.is_some() || entity.is_some() || deselect || clear) {
        return Err(invalid(
            "sample, index and frame act on the history: give them without a new selection or clear",
        ));
    }
    if usize::from(object.is_some()) + usize::from(entity.is_some()) + usize::from(deselect) > 1 {
        return Err(invalid("give one of object, entity or deselect"));
    }
    if radius.is_some_and(|r| !(r > 0.0 && r <= 1000.0)) {
        return Err(invalid("radius is above 0 and at most 1000"));
    }
    if history > MAX_SAMPLES {
        return Err(invalid("history is at most 600"));
    }
    let lab = &mut app.physics_lab;
    if (object.is_some() || entity.is_some()) && !lab.live() {
        return Err(err(
            code::REFUSED,
            "no paired game is in a level (game.status says why)",
        ));
    }
    if object.is_some() || entity.is_some() {
        lab.select(Some(Subject {
            object: object.map(str::to_owned),
            entity: entity.map(str::to_owned),
        }));
    } else if deselect {
        lab.select(None);
    }
    if focus.is_some() || radius.is_some() {
        let focus = focus.map_or_else(|| lab.focus.clone(), str::to_owned);
        lab.look_at(&focus, radius.unwrap_or(lab.radius));
    }
    if clear {
        lab.clear_history();
    }
    if scrubs {
        if lab.cursor().is_none() {
            return Err(err(code::REFUSED, "there is no sample yet"));
        }
        match (sample, index) {
            (Some("previous"), _) => lab.pick_by(-1),
            (Some("next"), _) => lab.pick_by(1),
            (Some(_), _) => lab.latest(),
            (None, Some(i)) => lab.pick(i),
            (None, None) => {}
        }
        if frame {
            frame_cursor(app).map_err(|why| err(code::REFUSED, why))?;
        }
    }
    let lab = &mut app.physics_lab;
    if stop {
        lab.end_lease();
    } else {
        lab.renew_lease(Instant::now());
    }
    let mut out = lab.view(history);
    out["lease_s"] = json!(if stop { 0 } else { LEASE.as_secs() });
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::Api;
    use crate::app::physics_lab::Key;

    #[test]
    fn the_history_is_scrubbed_without_a_new_selection() {
        let mut app = App::new();
        let mut api = Api::new();
        app.physics_lab.follow(Some(Key {
            pairing: 1,
            map: "example".into(),
            activation: 1,
        }));
        let e = api
            .call(&mut app, m::PHYSICS_INSPECT, json!({"sample": "previous"}))
            .unwrap_err();
        assert_eq!(e.code, code::REFUSED);
        for t in 0..3 {
            app.physics_lab.record(t, [t as f64, 0.0, 0.0]);
        }
        for bad in [
            json!({"sample": "first"}),
            json!({"sample": "next", "index": 0}),
            json!({"index": 0, "clear": true}),
        ] {
            let e = api
                .call(&mut app, m::PHYSICS_INSPECT, bad.clone())
                .unwrap_err();
            assert_eq!(e.code, code::INVALID_PARAMS, "{bad}");
        }
        let v = api
            .call(&mut app, m::PHYSICS_INSPECT, json!({"sample": "previous"}))
            .unwrap();
        assert_eq!(
            (
                v["cursor"]["index"].as_u64(),
                v["cursor"]["following"].as_bool()
            ),
            (Some(1), Some(false))
        );
        let v = api
            .call(&mut app, m::PHYSICS_INSPECT, json!({"sample": "latest"}))
            .unwrap();
        assert_eq!(
            (
                v["cursor"]["index"].as_u64(),
                v["cursor"]["following"].as_bool()
            ),
            (Some(2), Some(true))
        );
        // No level is open here, so the sample cannot be framed.
        let e = api
            .call(
                &mut app,
                m::PHYSICS_INSPECT,
                json!({"index": 0, "frame": true}),
            )
            .unwrap_err();
        assert_eq!(e.code, code::REFUSED);
    }

    #[test]
    fn selecting_needs_a_level_and_bad_params_change_nothing() {
        let mut app = App::new();
        let mut api = Api::new();
        let refused = api.call(
            &mut app,
            m::PHYSICS_INSPECT,
            json!({"object": "crate.00000001"}),
        );
        assert_eq!(refused.unwrap_err().code, code::REFUSED);

        app.physics_lab.follow(Some(Key {
            pairing: 1,
            map: "example".into(),
            activation: 1,
        }));
        for bad in [
            json!({"object": "crate.00000001", "entity": "000000aa"}),
            json!({"object": "crate.00000001", "radius": 0}),
            json!({"object": "crate.00000001", "history": 601}),
        ] {
            let e = api
                .call(&mut app, m::PHYSICS_INSPECT, bad.clone())
                .unwrap_err();
            assert_eq!(e.code, code::INVALID_PARAMS, "{bad}");
            assert!(app.physics_lab.subject().is_none(), "{bad}");
        }
        let v = api
            .call(
                &mut app,
                m::PHYSICS_INSPECT,
                json!({"object": "crate.00000001", "focus": "", "radius": 4}),
            )
            .unwrap();
        assert_eq!(v["selected"]["object"], "crate.00000001");
        assert_eq!(
            (
                v["focus"].as_str(),
                v["radius"].as_f64(),
                v["lease_s"].as_u64()
            ),
            (Some(""), Some(4.0), Some(10))
        );
        assert!(
            app.physics_lab.take_wanted(Instant::now()),
            "the call leases the reads"
        );
        let v = api
            .call(
                &mut app,
                m::PHYSICS_INSPECT,
                json!({"deselect": true, "stop": true}),
            )
            .unwrap();
        assert_eq!(v["selected"], Value::Null);
        assert!(!app.physics_lab.take_wanted(Instant::now()));
    }
}
