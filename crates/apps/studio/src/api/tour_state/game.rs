use std::time::Instant;

use serde_json::{Value, json};

use crate::{
    App,
    play::{
        engine::live::{self, Live, ObjectsView, Part, PoolBar, Selected, SessionView},
        try_it,
    },
};

pub(super) const TICK: u64 = 9_120;
const OBJECT: u32 = 0x0100_0004;
const DRIVE_SPEED: [f32; 8] = [22.0, 31.0, 44.0, 49.0, 48.0, 51.0, 52.0, 54.0];
const TICKS_PER_SECOND: u64 = 60;
const DRIVE_START: u64 = TICK - (DRIVE_SPEED.len() as u64 - 1) * TICKS_PER_SECOND;
const SELECTED: &str = "vehicle.8";
const PLAYER_NAMES: [&str; 5] = ["Spartan (stand-in)", "Rook", "Kite", "Anvil", "Flint"];

pub(super) fn roster() -> crate::play::roster::Roster {
    use crate::play::roster::{Bot, Roster};
    let mut roster = Roster::default();
    roster.bots = Some(PLAYER_NAMES.iter().skip(1).enumerate().map(|(i, name)| Bot {
        handle: i as u32 + 1,
        name: (*name).into(),
        skill: "Normal".into(),
        player: Some(format!("player.{}", i + 1)),
    }).collect());
    roster
}

#[cfg(test)]
#[test]
fn the_playing_roster_matches_the_sampled_players() {
    let roster = roster();
    let bots = roster.bots.as_deref().unwrap();
    let players = sample(None, true, None).players;
    assert_eq!(bots.iter().map(|bot| bot.name.as_str()).collect::<Vec<_>>(),
        players.iter().skip(1).map(|p| p.name.as_str()).collect::<Vec<_>>());
}

pub(super) fn sample(
    placement: Option<live_mirror::Sample>,
    playing: bool,
    trial: Option<(try_it::Kind, map::TagId)>,
) -> live_mirror::Sample {
    use agent_proto::live::{Object, Player};

    let mut sample = placement.unwrap_or_else(|| live_mirror::Sample {
        epoch: 1,
        tick: TICK,
        stale: false,
        objects: Vec::new(),
        players: Vec::new(),
        cameras: Vec::new(),
    });
    let count = if playing { PLAYER_NAMES.len() } else { 1 };
    for (i, &name) in PLAYER_NAMES[..count].iter().enumerate() {
        let index = i as u16;
        let unit = 0x0100_0010 + u32::from(index);
        let team = (i % 2) as i16;
        sample.objects.push(Object {
            id: unit,
            position: [1.0, i as f32 * 2.0, 0.4],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            scale: 1.0,
            body: 1.0,
            shield: 1.0,
            ..Default::default()
        });
        sample.players.push(Player {
            index,
            name: name.into(),
            team,
            unit: Some(unit),
            local_user: (index == 0).then_some(0),
            aim: [1.0, 0.0, 0.0],
            ..Default::default()
        });
    }
    if let Some((try_it::Kind::Drive, tag)) = trial {
        sample.objects.push(Object {
            id: 0x0100_0008,
            kind: crate::play::select::VEHICLE,
            tag: Some(tag.0),
            position: [14.2, -6.8, 0.4],
            velocity: [54.0 / (3.048 * 3.6), 0.0, 0.0],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            scale: 1.0,
            body: 0.86,
            ..Default::default()
        });
    }
    sample
}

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
            PLAYER_NAMES.map(str::to_owned).into()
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
    let rows: Vec<_> = vehicles
        .into_iter()
        .map(|(id, name, pos, team)| {
            json!({
                "id": id, "kind": "vehicle", "tag_name": format!(r"objects\vehicles\{name}\{name}"),
                "pos": pos, "team": team
            })
        })
        .collect();
    live.set_filter("vehicle");
    live.select(Some(SELECTED.into()));
    live.objects = ObjectsView {
        pools: Some(Part {
            value: [
                ("objects", 342, 2048),
                ("players", 4, 16),
                ("effects", 64, 256),
                ("particles", 1270, 2048),
                ("lights", 89, 512),
            ]
            .into_iter()
            .map(|(name, used, capacity)| PoolBar {
                name: name.into(),
                used: Some(used),
                capacity: Some(capacity),
            })
            .collect(),
            at: now,
        }),
        memory: live::parse_memory(&json!({
            "footprint_bytes": 2_100_000_000u64, "peak_bytes": 2_300_000_000u64
        }))
        .map(|value| Part { value, at: now }),
        table: Some(Part {
            value: live::parse_table(
                &json!({
                    "at": {"tick": TICK}, "total": 342, "offset": 0, "more": true, "objects": rows
                }),
                live.query.clone(),
            ),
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
        "sky",
        "structure",
        "objects",
        "shadows",
        "water",
        "fog",
        "particles",
        "bloom",
        "motion blur",
        "HUD",
    ]
    .into_iter()
    .map(|name| {
        let on = name != "motion blur";
        json!({
            "id": format!("pass.{}", name.to_lowercase().replace(' ', "_")),
            "name": name, "requested": if on { "on" } else { "off" }, "scheduled": on
        })
    })
    .collect();
    json!({"tree": {"views": [], "frame_ops": []}, "passes": passes})
}

fn drive_reading(tick: u64) -> (u64, u64, f64, f32) {
    let second = ((tick - DRIVE_START) / TICKS_PER_SECOND) as usize;
    (
        1,
        tick,
        TICKS_PER_SECOND as f64,
        DRIVE_SPEED[second] / (3.048 * 3.6),
    )
}

fn drive_telemetry() -> try_it::DriveTelemetry {
    try_it::DriveTelemetry {
        rpm: 3_280,
        gear: 3,
        steering_degrees: -12,
        wheels_down: [true; 4],
    }
}

pub(crate) fn advance_drive(app: &mut App) -> bool {
    if !super::driving() {
        return false;
    }
    if let Some((_, tick, _, _)) = app.pairing.trying.speed {
        let next = (tick + TICKS_PER_SECOND).min(TICK);
        app.pairing.trying.speed = Some(drive_reading(next));
    }
    true
}

pub(super) struct Readings {
    live: Live,
    passes: Option<Value>,
    timing: Option<Value>,
    trying: Option<try_it::View>,
    journal: Option<Vec<Value>>,
}

impl Readings {
    pub(super) fn show(app: &mut App, game: super::Game) -> Self {
        let playing = game == super::Game::Playing;
        let driving = game == super::Game::Drive;
        let mut fixture = readings(app.loaded_map(), playing);
        if let Some(session) = &mut fixture.session {
            session.paused = Some(game == super::Game::Paused);
        }
        let pair = &mut app.pairing;
        let old = Self {
            live: std::mem::replace(&mut pair.engine_live, fixture),
            passes: pair.engine.passes.replace(passes()),
            timing: pair.engine.capture.replace(json!({
                "frames": 60, "fps": 60.0,
                "frame_ms": {"mean": 16.67, "p95": 17.0, "max": 27.1},
                "phases": {"cpu": {"mean": 4.0, "p95": 5.0, "max": 6.0}}
            })),
            trying: driving.then(|| std::mem::take(&mut pair.trying)),
            journal: playing.then(|| {
                std::mem::replace(
                    &mut pair.journal,
                    vec![
                        json!({"id":1,"addr":0,"name":"Bridge lamp, strength 1.40","live":true}),
                        json!({"id":2,"addr":4,"name":"Move the west start","live":false}),
                    ],
                )
            }),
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
            trial.speed = Some(drive_reading(DRIVE_START));
            trial.drive = Some(drive_telemetry());
            trial.vitality = Some([0.86, 0.0]);
        }
        old
    }

    pub(super) fn restore(self, app: &mut App) {
        let pair = &mut app.pairing;
        pair.engine_live = self.live;
        pair.engine.passes = self.passes;
        pair.engine.capture = self.timing;
        if let Some(trying) = self.trying {
            pair.trying = trying;
        }
        if let Some(journal) = self.journal {
            pair.journal = journal;
        }
    }
}

/// Reuse the live-object test's sampled placement, with the selected
/// real placement's transform, tag and object type.
pub(super) fn selected_sample(app: &App) -> Option<live_mirror::Sample> {
    let (block, index) = app.session.selected()?;
    let marker = app
        .session
        .markers()
        .iter()
        .find(|m| m.block == block && m.index == index)?;
    let (kind, tag) = if block == scenario_edit::BlockKind::NetgameEquipment {
        let placed = app.session.scenario()?.object_tag(block, index)?;
        let vehicle = match &placed.group.0 {
            b"vehi" => Some(placed.id),
            b"vehc" => app
                .tags
                .tag_refs(placed.id, None)
                .links
                .into_iter()
                .filter(|link| link.via.starts_with("entries[") && link.via.ends_with("].object"))
                .map(|link| link.tag)
                .find(|&tag| app.tags.tag(tag).is_some_and(|t| &t.group.0 == b"vehi")),
            _ => return None,
        };
        (crate::play::select::VEHICLE, vehicle.or(Some(placed.id)))
    } else {
        (
            u8::try_from(scenario_edit::layout::block(block).object_type?).ok()?,
            marker.object,
        )
    };
    Some(live_mirror::Sample {
        epoch: 1,
        tick: TICK,
        stale: false,
        cameras: Vec::new(),
        players: Vec::new(),
        objects: vec![agent_proto::live::Object {
            id: OBJECT,
            position: marker.position,
            forward: marker.axes[0],
            up: marker.axes[2],
            scale: marker.scale,
            tag: tag.map(|id| id.0),
            placement: Some(u16::try_from(index).ok()?),
            kind,
            body: 1.0,
            ..Default::default()
        }],
    })
}

/// Netgame equipment can produce a vehicle without a direct placement
/// index in the live object table. Keep the underlying placement selected
/// and associate this object only while the private sample is on show.
pub(crate) fn selected_object(app: &App) -> Option<u32> {
    let (block, _) = app.session.selected()?;
    (super::game_readings()
        && block == scenario_edit::BlockKind::NetgameEquipment
        && app
            .pairing
            .shown
            .as_ref()?
            .objects
            .iter()
            .any(|o| o.id == OBJECT))
    .then_some(OBJECT)
}

#[cfg(test)]
#[test]
fn drive_telemetry_reports_the_range_pose() {
    let reading = drive_telemetry();
    assert_eq!((reading.gear, reading.steering_degrees), (3, -12));
    assert!(reading.wheels_down.into_iter().all(|down| down));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::play::engine::live::{State, Which};

    #[test]
    fn readings_offer_a_selected_warthog_with_memory_and_passes() {
        let live = readings(Some("coagulation"), true);
        assert!(
            Which::ALL
                .into_iter()
                .all(|page| live.state(page) == State::Ready)
        );
        assert_eq!(
            live.session
                .as_ref()
                .unwrap()
                .players
                .as_ref()
                .unwrap()
                .len(),
            5
        );
        assert_eq!(live.query.selected.as_deref(), Some(SELECTED));
        assert_eq!(live.objects.table.unwrap().value.rows.len(), 8);
        assert_eq!(live.objects.pools.unwrap().value.len(), 5);
        let passes = crate::play::render_passes::rows(&passes());
        let ids: Vec<_> = passes.iter().map(|row| row.id.as_str()).collect();
        assert_eq!(ids, [
            "passes", "pass.sky", "pass.structure", "pass.objects", "pass.shadows",
            "pass.water", "pass.fog", "pass.particles", "pass.bloom", "pass.motion_blur", "pass.hud",
        ]);
    }
}
