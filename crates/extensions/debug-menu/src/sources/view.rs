//! View: what is drawn. The world debug views (`debug.views`,
//! `debug.view`) are on the page itself; the renderer's own switches and
//! parameters (`render.toggle`, `render.param`) are one page down, and
//! the graphics settings are the Video page of Settings.
//!
//! The **Free camera** row is `render.flycam`: on, the player's own pad or
//! keys and mouse fly the view and the unit stands still; off gives the view
//! back (docs/extensions/agent/agent-api-render-checks.md, "`render.flycam`").
//! Camera speed is its `speed`; Teleport to camera puts the local player at
//! the camera's eye, facing its way (`sim.state.set`, a host write).
//!
//! The quick switches are the renderer's own pass toggles
//! (`pass.first_person`, `pass.sky`, `pass.fog`, by `render.toggle`), and
//! Draw mode is `render.mode` (wireframe, normals, lightmap, ...).
//!
//! The `overrides` toggle (all shader overrides on or off) is on the
//! Dev > Shader overrides page, not here.

use serde_json::{Value, json};

use super::method::{HOST_SCREENSHOT, RENDER_FLYCAM, RENDER_MODE, RENDER_PARAM, RENDER_TOGGLE, SIM_SESSION, SIM_STATE_SET, SIM_VIEW};
use super::{get, humanize, list, local_player, problem, str_of, writes_blocked};
use crate::model::{Answer, Call, Row, Section, Setter};

/// The renderer's pass switches the page offers directly, by toggle name.
const QUICK: [(&str, &str); 3] = [
    ("pass.first_person", "First-person weapon"),
    ("pass.sky", "Sky"),
    ("pass.fog", "Fog"),
];

/// The free camera's speeds, as multiples of Theater's free camera.
const SPEEDS: [f64; 7] = [0.25, 0.5, 1.0, 2.0, 4.0, 8.0, 16.0];

/// The default draw range, world units (`agent_proto::debug`).
const RANGE_DEFAULT: i64 = 48;
/// Range steps by this much: a range is judged by eye, not unit by unit.
const RANGE_STEP: i64 = 8;

pub fn section() -> Section {
    Section {
        id: "view".into(),
        title: "View".into(),
        about: "free camera, weapon/sky/fog, draw mode, debug views, passes".into(),
        calls: vec![
            Call::bare(agent_proto::debug::method::VIEWS),
            Call::bare(RENDER_FLYCAM),
            Call::bare(RENDER_TOGGLE),
            Call::bare(RENDER_MODE),
            Call::new(SIM_VIEW, json!({"roots": ["player"]})),
            Call::bare(SIM_SESSION),
        ],
        rows: view_rows,
    }
}

pub fn pages() -> Vec<Section> {
    vec![Section {
        id: "view/render".into(),
        title: "Render passes".into(),
        about: "the renderer's switches and parameters".into(),
        calls: vec![Call::bare(RENDER_TOGGLE), Call::bare(RENDER_PARAM)],
        rows: render_rows,
    }]
}

fn view_rows(a: &[Answer]) -> Vec<Row> {
    let mut rows = camera_rows(a);
    rows.extend(quick_rows(a));
    rows.push(Row::heading("Debug views"));
    rows.extend(debug_view_rows(a));
    rows.push(
        Row::action("Take screenshot", Call::bare(HOST_SCREENSHOT))
            .on_ok(shot_toast)
            .about("the newest frame as a PNG, in the game's screenshots directory"),
    );
    rows.push(Row::open("Render passes", "view/render"));
    rows.push(Row::open("Graphics settings", "settings/video"));
    rows
}

/// Free camera, its speed, and Teleport to camera.
fn camera_rows(a: &[Answer]) -> Vec<Row> {
    let state = get(a, 1);
    let on = state.as_ref().ok().and_then(|v| v["on"].as_bool()).unwrap_or(false);
    let mut rows = vec![flycam_row(a)];
    let speed = state.as_ref().ok().and_then(|v| v["speed"].as_f64()).unwrap_or(1.0);
    let speed_row = Row::choice(
        "Camera speed",
        json!(speed),
        SPEEDS.iter().map(|s| (json!(s), format!("{s}x"))).collect(),
        Setter::new(RENDER_FLYCAM, json!({}), "speed"),
    )
    .about("times Theater's free camera; while flying, D-pad up and down double and halve it");
    rows.push(match &state {
        Err(e) => speed_row.disabled(e.clone()),
        Ok(_) => speed_row,
    });
    rows.push(teleport_row(a, on));
    rows
}

/// Teleport to camera: the local player to the free camera's eye, facing
/// its way. Greyed while the camera is off, with no local player, or in a
/// session that refuses host writes.
fn teleport_row(a: &[Answer], on: bool) -> Row {
    let fly = get(a, 1).ok();
    let me = get(a, 4).ok().and_then(|v| local_player(&v));
    let eye = fly.as_ref().and_then(|v| super::vec3(&v["eye"]));
    let why = if !on {
        Some("turn the free camera on first".to_owned())
    } else if let Some(w) = writes_blocked(a, 5) {
        Some(w)
    } else if me.is_none() {
        Some("no local player in the game".to_owned())
    } else if eye.is_none() {
        Some("the free camera has no pose yet".to_owned())
    } else {
        None
    };
    let call = match (&me, eye) {
        (Some(me), Some(eye)) => {
            let deg = |k: &str| fly.as_ref().and_then(|v| v[k].as_f64()).unwrap_or(0.0).to_degrees();
            Call::new(
                SIM_STATE_SET,
                json!({"player": me.id, "pos": eye, "yaw": deg("yaw"), "pitch": deg("pitch").clamp(-89.0, 89.0)}),
            )
        }
        _ => Call::bare(SIM_STATE_SET),
    };
    let row = Row::action("Teleport to camera", call)
        .on_ok(|_| "teleported to the camera".into())
        .about("puts you where the free camera is, facing its way; switch the camera off to play from there");
    match why {
        Some(w) => row.disabled(w),
        None => row,
    }
}

/// The pass switches in [`QUICK`] the renderer declares, and Draw mode.
fn quick_rows(a: &[Answer]) -> Vec<Row> {
    let mut rows = Vec::new();
    if let Ok(v) = get(a, 2) {
        let toggles = list(&v, "toggles");
        for (name, label) in QUICK {
            if let Some(t) = toggles.iter().find(|t| t["name"] == name) {
                let row = toggle_row(t);
                rows.push(Row { label: label.to_owned(), ..row });
            }
        }
    }
    match get(a, 3) {
        Ok(v) => {
            let choices: Vec<(Value, String)> = list(&v, "modes")
                .iter()
                .filter(|m| m["why"].is_null())
                .map(|m| (m["name"].clone(), humanize(&str_of(m, "name"))))
                .collect();
            if !choices.is_empty() {
                rows.push(
                    Row::choice("Draw mode", v["mode"].clone(), choices, Setter::new(RENDER_MODE, json!({}), "name"))
                        .about("draws the frame lit, as wireframe, normals, depth, overdraw or a lightmap view"),
                );
            }
        }
        Err(e) => rows.push(problem("Draw mode", e)),
    }
    rows
}

/// The world debug views, their range and trace lifetime.
fn debug_view_rows(a: &[Answer]) -> Vec<Row> {
    use agent_proto::debug::{RANGE, TRACE_TICKS, ViewsResult, method};
    let state: ViewsResult =
        match get(a, 0).and_then(|v| serde_json::from_value(v).map_err(|e| e.to_string())) {
            Ok(state) => state,
            Err(e) => return vec![problem("Debug views", e)],
        };
    let mut rows: Vec<_> = state
        .views
        .into_iter()
        .map(|v| {
            let row = Row::toggle(
                v.label,
                v.on,
                Setter::new(method::VIEW, json!({"name": v.name}), "on"),
            );
            match v.why {
                Some(why) if !v.on => row.disabled(why),
                Some(why) => row.about(why),
                None => row,
            }
        })
        .collect();
    let setting = |key| Setter::new(method::VIEW, json!({}), key);
    rows.push(
        Row::int(
            "Range (world units)",
            state.range.into(),
            RANGE_STEP,
            ((*RANGE.start()).into(), (*RANGE.end()).into()),
            setting("range"),
        )
        // Explicit: the step scaled to the 1..=512 range would be ten.
        .step(RANGE_STEP as f64)
        .default_value(RANGE_DEFAULT)
        .about("how far from you the debug views draw"),
    );
    rows.push(
        Row::int(
            "Trace lifetime (ticks)",
            state.trace_ticks.into(),
            1,
            ((*TRACE_TICKS.start()).into(), (*TRACE_TICKS.end()).into()),
            setting("trace_ticks"),
        )
        .about("how long a collision trace stays on screen; 30 ticks is a second"),
    );
    rows
}

/// Free camera, from the `render.flycam` answer at 1 (`{}` reads it).
fn flycam_row(a: &[Answer]) -> Row {
    let state = get(a, 1);
    let on = state.as_ref().ok().and_then(|v| v["on"].as_bool()).unwrap_or(false);
    let row = Row::toggle(
        "Free camera",
        on,
        Setter::new(RENDER_FLYCAM, json!({}), "on"),
    )
    .about(
        "left stick or WASD moves, right stick or mouse looks, triggers or A rise and fall, \
         a bumper boosts, D-pad up/down speed, B ends it",
    );
    match state {
        Err(e) if !on => row.disabled(e),
        _ => row,
    }
}

/// `screenshot <file>`: the file the shot was written to.
fn shot_toast(v: &Value) -> String {
    match v["path"]
        .as_str()
        .and_then(|p| p.rsplit(['/', '\\']).next())
        .filter(|n| !n.is_empty())
    {
        Some(name) => format!("saved {name}"),
        None => "screenshot saved".into(),
    }
}

fn render_rows(a: &[Answer]) -> Vec<Row> {
    let mut out = Vec::new();
    match get(a, 0) {
        Ok(v) => out.extend(
            list(&v, "toggles")
                .iter()
                .filter(|t| t["name"] != "overrides")
                .map(toggle_row),
        ),
        Err(e) => out.push(problem("Switches", e)),
    }
    match get(a, 1) {
        Ok(v) => out.extend(list(&v, "params").iter().map(param_row)),
        Err(e) => out.push(problem("Parameters", e)),
    }
    if out.is_empty() {
        out.push(Row::info("No render switches", "").about("the renderer declares none"));
    }
    out
}

/// A `render.toggle` entry. One that says `restart` is greyed with it.
fn toggle_row(t: &Value) -> Row {
    let name = str_of(t, "name");
    let row = Row::toggle(
        humanize(&name),
        t["on"].as_bool().unwrap_or(false),
        Setter::new(RENDER_TOGGLE, json!({ "name": name }), "on"),
    )
    .about(str_of(t, "about"));
    restart(row, t)
}

/// A `render.param` entry: a float, stepped by a tenth of its default
/// (0.05 when that is 0).
fn param_row(p: &Value) -> Row {
    let name = str_of(p, "name");
    let default = p["default"].as_f64().unwrap_or(0.0);
    let step = if default == 0.0 {
        0.05
    } else {
        nice_step(default.abs() / 10.0)
    };
    let row = Row::float(
        humanize(&name),
        p["value"].as_f64().unwrap_or(default),
        step,
        (f64::MIN, f64::MAX),
        Setter::new(RENDER_PARAM, json!({ "name": name }), "value"),
    )
    .default_value(default)
    .about(str_of(p, "about"));
    restart(row, p)
}

/// 1, 2 or 5 times a power of ten, at most `v`.
fn nice_step(v: f64) -> f64 {
    let p = 10f64.powf(v.log10().floor());
    [5.0, 2.0, 1.0]
        .into_iter()
        .map(|m| m * p)
        .find(|s| *s <= v * (1.0 + 1e-9))
        .unwrap_or(p)
}

fn restart(row: Row, v: &Value) -> Row {
    match v["restart"].as_str() {
        Some(why) => row.disabled(format!("takes effect on restart: {why}")),
        None => row,
    }
}

#[cfg(test)]
mod tests {
    use super::super::fake::{Game, page, row};
    use super::*;
    use crate::model::Edit;

    #[test]
    fn debug_views_have_a_range_that_steps_by_eight() {
        let mut g = Game::default();
        let rows = page(&mut g, "view");
        let labels: Vec<_> = rows.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "Free camera",
                "Camera speed",
                "Teleport to camera",
                "First-person weapon",
                "Sky",
                "Fog",
                "Draw mode",
                "Debug views",
                "Hitboxes",
                "Range (world units)",
                "Trace lifetime (ticks)",
                "Take screenshot",
                "Render passes",
                "Graphics settings"
            ]
        );
        assert_eq!(
            row(&rows, "Sky").set.as_ref().unwrap().call(json!(false)).to_string(),
            r#"render.toggle {"name":"pass.sky","on":false}"#
        );
        let mode = row(&rows, "Draw mode");
        assert_eq!(mode.shown(), "Lit");
        assert_eq!(mode.stepped(1), Some(json!("wireframe")), "lights is refused, so not offered");
        let range = row(&rows, "Range (world units)");
        assert_eq!(range.stepped(1), Some(json!(56)));
        assert_eq!(range.stepped(-1), Some(json!(40)));
        assert_eq!(row(&rows, "Hitboxes").set.as_ref().unwrap().call(json!(true)).to_string(), r#"debug.view {"name":"hitboxes","on":true}"#);
        assert_eq!(
            row(&rows, "Graphics settings").edit,
            Edit::Open("settings/video".into())
        );
    }

    #[test]
    fn a_view_the_game_cannot_draw_is_greyed_with_why() {
        let a: Vec<Answer> = vec![Some(Ok(json!({"views": [
            {"name": "hitboxes", "label": "Hitboxes", "on": false},
            {"name": "traces", "label": "Traces", "on": false, "why": "entry unavailable"},
            {"name": "kill_volumes", "label": "Kill volumes", "on": true, "why": "partly drawn"},
        ], "range": 48, "trace_ticks": 30})))];
        let rows = view_rows(&a);
        assert_eq!(row(&rows, "Hitboxes").disabled, None);
        assert_eq!(
            row(&rows, "Traces").disabled.as_deref(),
            Some("entry unavailable")
        );
        // One that is on stays switchable (to turn it off), with the note.
        let kill = row(&rows, "Kill volumes");
        assert_eq!(kill.disabled, None);
        assert_eq!(kill.about, "partly drawn");
    }

    #[test]
    fn free_camera_is_render_flycam_and_says_why_when_it_cannot() {
        let mut g = Game::default();
        let rows = page(&mut g, "view");
        let r = row(&rows, "Free camera");
        assert_eq!(r.value, json!(false));
        assert!(r.disabled.is_none());
        assert_eq!(
            r.set.as_ref().unwrap().call(json!(true)).to_string(),
            r#"render.flycam {"on":true}"#
        );
        // On shows on, and stays switchable.
        g.flycam = true;
        let rows = page(&mut g, "view");
        assert_eq!(row(&rows, "Free camera").value, json!(true));
        // A game without the method greys it with the refusal.
        let a: Vec<Answer> = vec![
            Some(Ok(json!({"views": [], "range": 48, "trace_ticks": 30}))),
            Some(Err("no loaded scenario".into())),
        ];
        let rows = view_rows(&a);
        assert_eq!(row(&rows, "Free camera").disabled.as_deref(), Some("no loaded scenario"));
        assert_eq!(row(&rows, "Camera speed").disabled.as_deref(), Some("no loaded scenario"));
    }

    #[test]
    fn camera_speed_and_teleport_follow_the_free_camera() {
        let mut g = Game::default();
        let rows = page(&mut g, "view");
        assert_eq!(row(&rows, "Camera speed").shown(), "1x");
        assert_eq!(row(&rows, "Camera speed").stepped(1), Some(json!(2.0)));
        assert_eq!(
            row(&rows, "Camera speed").set.as_ref().unwrap().call(json!(2.0)).to_string(),
            r#"render.flycam {"speed":2.0}"#
        );
        assert_eq!(
            row(&rows, "Teleport to camera").disabled.as_deref(),
            Some("turn the free camera on first")
        );
        g.flycam = true;
        let rows = page(&mut g, "view");
        let t = row(&rows, "Teleport to camera");
        assert!(t.disabled.is_none(), "{t:?}");
        let Edit::Action(call) = &t.edit else { panic!("an action") };
        assert_eq!(call.method, "sim.state.set");
        assert_eq!(call.params["player"], "player.1");
        assert_eq!(call.params["pos"], json!([10.0, 20.0, 30.0]));
        assert!((call.params["yaw"].as_f64().unwrap() - 90.0).abs() < 1e-6);
        // In co-op the teleport is a host write the session refuses.
        let mut g = Game { kind: "coop_host", flycam: true, ..Game::default() };
        let rows = page(&mut g, "view");
        assert!(row(&rows, "Teleport to camera").disabled.as_deref().unwrap().contains("co-op"));
    }

    #[test]
    fn take_screenshot_saves_the_newest_frame() {
        let mut g = Game::default();
        let rows = page(&mut g, "view");
        let r = row(&rows, "Take screenshot");
        assert!(r.disabled.is_none());
        let Edit::Action(call) = &r.edit else {
            panic!("an action")
        };
        assert_eq!(*call, Call::bare("host.screenshot"));
        let result = g.call(call).unwrap();
        assert_eq!(shot_toast(&result), "saved h2-123.png");
    }

    #[test]
    fn render_passes_leave_out_the_overrides_switch() {
        let mut g = Game::default();
        let rows = page(&mut g, "view/render");
        let labels: Vec<_> = rows.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(labels, ["Fog", "Pass first person", "Pass sky", "Pass fog", "Gain"]);
        assert_eq!(
            row(&rows, "Gain").set.as_ref().unwrap().call(json!(1.1)).to_string(),
            r#"render.param {"name":"gain","value":1.1}"#
        );
        // A tenth of the default.
        assert_eq!(row(&rows, "Gain").stepped(1), Some(json!(1.1)));
    }

    #[test]
    fn a_restart_only_switch_says_so() {
        let t = json!({"name": "fog", "on": false, "about": "", "restart": "read at map load"});
        assert_eq!(
            toggle_row(&t).disabled.as_deref(),
            Some("takes effect on restart: read at map load")
        );
        assert_eq!(nice_step(0.1), 0.1);
        assert_eq!(nice_step(0.25), 0.2);
    }
}
