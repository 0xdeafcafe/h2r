use std::time::Instant;

use serde_json::{Value, json};

use crate::{
    App,
    play::{engine::live::{self, Live, ObjectsView, Part, PoolBar, Selected, SessionView}, try_it},
};

pub(super) const TICK: u64 = 9_120;
const SELECTED: &str = "vehicle.8";

fn readings(map: Option<&str>, playing: bool) -> Live {
    let now = Instant::now();
    let mut live = Live::default();
    live.rekey(Some(1));
    live.hold = true;
    live.session = Some(SessionView {
        map: map.map(str::to_owned),
        mode: Some("multiplayer".into()),
        phase: Some("gameplay".into()),
        paused: Some(false),
        tick: Some(TICK),
        map_ticks: Some(TICK),
        fps: Some(60.0),
        players: Some(if playing {
            ["Spartan (stand-in)", "Rook", "Kite", "Anvil", "Flint"].map(str::to_owned).into()
        } else {
            vec!["Spartan (stand-in)".into()]
        }),
        ..Default::default()
    });
    let vehicles = [
        ("vehicle.2", "banshee", [12.4, -18.5, 1.2], 0),
        ("vehicle.3", "banshee", [-13.0, 18.1, 1.2], 1),
        ("vehicle.5", "ghost", [22.8, -8.1, 0.3], 0),
        ("vehicle.7", "ghost", [-22.6, 8.3, 0.3], 1),
        (SELECTED, "warthog", [14.2, -6.8, 0.4], 0),
        ("vehicle.9", "warthog", [-13.8, 6.7, 0.4], 1),
        ("vehicle.11", "wraith", [26.0, -18.8, 1.5], 0),
        ("vehicle.12", "wraith", [-25.9, 18.2, 1.6], 1),
    ];
    let rows: Vec<_> = vehicles.into_iter().map(|(id, name, pos, team)| json!({
        "id": id, "kind": "vehicle", "tag_name": format!(r"objects\vehicles\{name}\{name}"),
        "pos": pos, "team": team
    })).collect();
    live.set_filter("vehicle");
    live.select(Some(SELECTED.into()));
    live.objects = ObjectsView {
        pools: Some(Part {
            value: [
                ("objects", 342, 2048), ("players", 4, 16), ("effects", 64, 256),
                ("particles", 1270, 2048), ("lights", 89, 512),
            ].into_iter().map(|(name, used, capacity)| PoolBar {
                name: name.into(),
                used: Some(used),
                capacity: Some(capacity),
            }).collect(),
            at: now,
        }),
        memory: live::parse_memory(&json!({
            "footprint_bytes": 2_100_000_000u64, "peak_bytes": 2_300_000_000u64
        })).map(|value| Part { value, at: now }),
        table: Some(Part {
            value: live::parse_table(&json!({
                "at": {"tick": TICK}, "total": 342, "offset": 0, "more": true, "objects": rows
            }), live.query.clone()),
            at: now,
        }),
        selected: Some(Part {
            value: Selected::Object(json!({
                "id": SELECTED, "name": "Warthog (stand-in)", "kind": "vehicle",
                "team": 0, "pos": [14.2, -6.8, 0.4], "velocity": [0.0, 0.0, 0.0],
                "body": 1.0, "tag_name": r"objects\vehicles\warthog\warthog",
                "tag_group": "vehi"
            })),
            at: now,
        }),
    };
    live.rendering = Some(vec![("textures".into(), 280.0), ("pipelines".into(), 40.0)]);
    live
}

fn passes() -> Value {
    let passes: Vec<_> = [
        "sky", "structure", "objects", "shadows", "water", "fog", "particles",
        "bloom", "motion blur", "HUD",
    ].into_iter().map(|name| {
        let on = name != "motion blur";
        json!({
            "id": format!("pass.{}", name.to_lowercase().replace(' ', "_")),
            "name": name, "requested": if on { "on" } else { "off" }, "scheduled": on
        })
    }).collect();
    json!({"tree": {"views": [], "frame_ops": []}, "passes": passes})
}

pub(super) struct Readings {
    live: Live,
    passes: Option<Value>,
    timing: Option<Value>,
    trying: try_it::View,
}

impl Readings {
    pub(super) fn show(app: &mut App, playing: bool, driving: bool) -> Self {
        let fixture = readings(app.loaded_map(), playing);
        let pair = &mut app.pairing;
        let old = Self {
            live: std::mem::replace(&mut pair.engine_live, fixture),
            passes: pair.engine.passes.replace(passes()),
            timing: pair.engine.capture.replace(json!({
                "frames": 60, "fps": 60.0,
                "frame_ms": {"mean": 16.67, "p95": 17.0, "max": 27.1},
                "phases": {"cpu": {"mean": 4.0, "p95": 5.0, "max": 6.0}}
            })),
            trying: std::mem::take(&mut pair.trying),
        };
        if driving
            && let Some((_, tag, crate::app::tag_view::PreviewRequest::Trial(try_it::Kind::Drive))) =
                app.tag_views.preview.as_ref()
        {
            let trial = &mut app.pairing.trying;
            trial.on = Some((try_it::Kind::Drive, *tag));
            trial.live = true;
            trial.place = try_it::Place::Range;
            trial.stage = true;
            trial.thing = Some(SELECTED.into());
            trial.seats = vec!["Driver".into(), "Passenger".into(), "Gunner".into()];
            trial.seat = Some("Driver".into());
            trial.speed = Some((1, TICK, 60.0, 54.0 / (3.048 * 3.6)));
            trial.vitality = Some([0.86, 0.0]);
        }
        old
    }

    pub(super) fn restore(self, app: &mut App) {
        let pair = &mut app.pairing;
        pair.engine_live = self.live;
        pair.engine.passes = self.passes;
        pair.engine.capture = self.timing;
        pair.trying = self.trying;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::play::engine::live::{State, Which};

    #[test]
    fn readings_offer_a_selected_warthog_with_memory_and_passes() {
        let live = readings(Some("coagulation"), true);
        assert!(Which::ALL.into_iter().all(|page| live.state(page) == State::Ready));
        assert_eq!(live.session.as_ref().unwrap().players.as_ref().unwrap().len(), 5);
        assert_eq!(live.query.selected.as_deref(), Some(SELECTED));
        assert_eq!(live.objects.table.unwrap().value.rows.len(), 8);
        assert_eq!(live.objects.pools.unwrap().value.len(), 5);
        assert_eq!(crate::play::render_passes::rows(&passes()).len(), 10);
    }
}
