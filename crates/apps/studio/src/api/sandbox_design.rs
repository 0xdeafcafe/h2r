//! Socket actions operate on the same draft and undo stacks as the screen.
use super::{MethodDef, P, Provider, Reply, def, err, hud};
use crate::app::menus::{MenusAction, OWN, Size};
use crate::{
    App,
    app::pieces::{Show, id_of, key_of},
    ui::sandbox::{self as desk, GAMES, Mode, Opens, weapons},
};
use agent_proto::RpcError;
use hud_edit::{HudSession, Mode as HudMode};
use serde_json::{Value, json};
use std::path::Path;
use studio_proto::code;

pub struct Design;
const RESULT: &str = r#"{"playback":"object","size":"string","width":"integer","position":"string","view":"string","picture_view":"now|before|game|difference","picture_state":"local|waiting|ready|failed","follow":"boolean","hold":"boolean","game":"string","panel":"string","panels":"[string]","piece":"string|null","pieces":"[object]","weapon":"string|null","fit":"object","state":"object","undo":"boolean","redo":"boolean"}"#;

pub(super) const TOUR_HUD_COMPARE: MethodDef = def(
    "tour.hud_compare",
    "Open the three HUD Compare columns in isolated serve mode. Two local variants of the open Halo 2 HUD stand in for the other games. No game starts and no HUD is saved.",
    r#"{"piece?":"string (default shield)","state?":"object"}"#,
    r#"{"view":"compare","piece":"string","stand_in":"boolean"}"#,
    r#"{}"#,
);

/// Reopen the real HUD's source for each example so the three columns have
/// separate edits and the normal counterpart and Differences code runs.
pub(super) fn tour_hud_compare(app: &mut App, p: &P) -> Reply {
    let piece = p.opt_str("piece")?.unwrap_or("shield");
    hud::state(app, p)?;
    desk::open(app, Mode::Design, 1, None).map_err(refused)?;
    pick(app, piece)?;
    let desk = &mut app.sandbox_design;
    let key = desk.pick.ok_or_else(|| refused("Pick a HUD piece".into()))?;
    let base = desk.sessions[1].as_ref().ok_or_else(|| refused("Open a Halo 2 HUD first".into()))?;
    let id = base.current.ok_or_else(|| refused("Open a player HUD first".into()))?;
    let widget = base.hud().and_then(|hud| hud.widget(key))
        .ok_or_else(|| refused("The selected HUD piece is unavailable".into()))?;
    let variant = |shift: i16| -> Result<HudSession, RpcError> {
        let failed = |error: anyhow::Error| err(code::FAILED, format!("{error:#}"));
        let mut session = HudSession::open(base.source.clone(), &base.name).map_err(failed)?;
        session.select(id).map_err(failed)?;
        for &overlay in &base.with {
            session.set_with(overlay, true).map_err(failed)?;
        }
        for mode in [HudMode::Full, HudMode::Half] {
            let (x, y) = widget.offset(mode);
            session.move_to(key, mode, (x.saturating_add(shift), y), false).map_err(failed)?;
        }
        Ok(session)
    };
    let left = variant(-8)?;
    let right = variant(16)?;
    desk.sessions[0] = Some(left);
    desk.sessions[2] = Some(right);
    desk.game = 2;
    desk::enter(app, Mode::Compare);
    let layout = app.frame.panes.edit("sandbox-compare");
    layout.show("state", crate::app::panes::Place::Below);
    layout.show("differences", crate::app::panes::Place::Foot);
    Ok(json!({"view":"compare", "piece":id_of(key), "stand_in":true}))
}
impl Provider for Design {
    fn methods(&self) -> Vec<MethodDef> {
        vec![
            def(
                "sandbox.mixer",
                "Open the mix on the current level. The draft stays separate from Play until applied.",
                r#"{"sandbox?":"string","apply?":"boolean","mode?":"multiplayer|campaign","row?":"gameplay|physics|weapons|vehicles|bipeds|characters|hud"}"#,
                r#"{"sandbox":"string","applied":"boolean"}"#,
                r#"{"sandbox":"halo2"}"#,
            ),
            def(
                "sandbox.try",
                "Queue one play of the selected mix without saving settings.",
                r#"{"sandbox?":"string"}"#,
                r#"{"queued":"boolean","sandbox":"string"}"#,
                r#"{}"#,
            ),
            def(
                "hud.weapons",
                "List installed weapon subjects and their source games.",
                r#"{}"#,
                r#"{"weapons":"[object]"}"#,
                r#"{}"#,
            ),
            def(
                "hud.design",
                "Open Design, Weapons or Compare. Set a view, play or seek a HUD example and render a local PNG.",
                r#"{"game?":"halo1|halo2|halo3","view?":"design|weapons|compare","picture_view?":"now|before|game|difference","follow?":"boolean","hold?":"boolean","weapon?":"string","piece?":"string","panel?":"string","state?":"object","size?":"string","width?":"integer","position?":"edges|centred","playback?":"hit|recharge|pause|resume|stop","at?":"number","out?":"string"}"#,
                RESULT,
                r#"{"game":"halo1","view":"design"}"#,
            ),
            def(
                "hud.design.set",
                "Edit one property of a selected HUD widget.",
                r#"{"piece?":"string","field":"string","value":"string"}"#,
                RESULT,
                r#"{"field":"x0","value":"-4"}"#,
            ),
            def(
                "hud.design.picture",
                "Fit the held weapon picture. Reset restores the import fitting.",
                r#"{"fit?":"object","reset?":"boolean","png?":"string"}"#,
                RESULT,
                r#"{"fit":{"turn":15,"size":90,"lines":50,"place":[0,1],"same":true}}"#,
            ),
            def(
                "hud.design.copy",
                "Copy a piece, the picked one when none is named, to the matching piece in a second HUD.",
                r#"{"piece?":"string","to":"halo1|halo2|halo3","whole?":"boolean"}"#,
                RESULT,
                r#"{"to":"halo3","whole":false}"#,
            ),
            def(
                "hud.design.history",
                "Undo or redo one edit in the current view.",
                r#"{"redo?":"boolean"}"#,
                RESULT,
                r#"{}"#,
            ),
            def(
                "hud.design.save",
                "Save these HUDs locally for the next level build.",
                r#"{}"#,
                RESULT,
                r#"{}"#,
            ),
            def(
                "hud.design.close",
                "Return to the previous document.",
                r#"{}"#,
                r#"{"closed":"boolean"}"#,
                r#"{}"#,
            ),
        ]
    }
    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        match method {
            "sandbox.mixer" | "sandbox.try" | "hud.weapons" | "hud.design"
            | "hud.design.picture" | "hud.design.set" | "hud.design.copy"
            | "hud.design.history" | "hud.design.close" | "hud.design.save" => {
                // Over the socket a call is held while the HUDs are built.
                app.reads.hud_call = app.reads.socket && matches!(method, "hud.design" | "hud.design.copy" | "hud.weapons");
                let reply = call(app, method, &P(params));
                app.reads.hud_call = false;
                Some(reply)
            }
            _ => None,
        }
    }
}

fn game(id: &str) -> Result<usize, RpcError> {
    GAMES
        .iter()
        .position(|g| *g == id)
        .ok_or_else(|| err(code::INVALID_PARAMS, "Choose halo1, halo2 or halo3"))
}
/// What a call says that is held until what it asked for is built. It runs
/// again then, so nobody reads this.
fn waits() -> Value {
    json!({"waits": true})
}
fn refused(why: String) -> RpcError {
    err(code::REFUSED, why)
}
fn pick(app: &mut App, id: &str) -> Result<(), RpcError> {
    let d = &mut app.sandbox_design;
    let piece = d.sessions[d.game]
        .as_ref()
        .and_then(|s| s.hud())
        .and_then(|h| {
            if id == "shield" {
                return h.widgets.iter().find(|w| desk::compare::is_shield(w));
            }
            if let Some(key) = key_of(id) {
                return h.widget(key);
            }
            let mut matches = h.widgets.iter().filter(|w| w.name == id);
            let first = matches.next()?;
            matches.next().is_none().then_some(first)
        })
        .ok_or_else(|| {
            err(
                code::INVALID_PARAMS,
                "Choose a piece ID or a unique widget name",
            )
        })?;
    d.pick = Some(piece.key);
    Ok(())
}
fn fit(base: weapons::Fit, patch: Option<&Value>) -> Result<weapons::Fit, RpcError> {
    let mut value = json!(base);
    if let Some(patch) = patch {
        let values = patch
            .as_object()
            .ok_or_else(|| err(code::INVALID_PARAMS, "fit must be an object"))?;
        for (k, v) in values {
            value[k] = v.clone();
        }
    }
    let f: weapons::Fit =
        serde_json::from_value(value).map_err(|why| err(code::INVALID_PARAMS, why.to_string()))?;
    if !matches!(f.source.as_str(), "model" | "game" | "own")
        || !(-180.0..=180.0).contains(&f.turn)
        || !(1.0..=100.0).contains(&f.size)
        || !(0.0..=100.0).contains(&f.lines)
    {
        return Err(err(
            code::INVALID_PARAMS,
            "Use model, game or own, turn -180 to 180, size 1 to 100 and lines 0 to 100",
        ));
    }
    Ok(f)
}
fn playback(app: &App, p: &P) -> Result<desk::playback::Playback, RpcError> {
    app.sandbox_design
        .playback
        .request(p.opt_str("playback")?, p.opt_f32("at")?)
        .map_err(|why| err(code::INVALID_PARAMS, why))
}

fn window(p: &P) -> Result<(Option<MenusAction>, Option<bool>), RpcError> {
    let size = p
        .opt_str("size")?
        .map(|s| {
            Size::from_key(s).ok_or_else(|| {
                err(
                    code::INVALID_PARAMS,
                    "Choose 480p, 720p, 1080p, 21:9, phone, browser, headset or own",
                )
            })
        })
        .transpose()?;
    let change = match p.opt_u64("width")? {
        Some(w)
            if (OWN[0] as u64..=OWN[1] as u64).contains(&w)
                && size.is_none_or(|s| s == Size::Own) =>
        {
            Some(MenusAction::Own(w as u32))
        }
        Some(_) => {
            return Err(err(
                code::INVALID_PARAMS,
                "Use a width of 640 to 1600 with size own",
            ));
        }
        None => size.map(MenusAction::Size),
    };
    let centred = match p.opt_str("position")? {
        Some("centred") => Some(true),
        Some("edges") => Some(false),
        Some(_) => return Err(err(code::INVALID_PARAMS, "Choose edges or centred")),
        None => None,
    };
    Ok((change, centred))
}

fn call(app: &mut App, method: &str, p: &P) -> Reply {
    if matches!(method, "sandbox.mixer" | "sandbox.try") {
        let id = p
            .opt_str("sandbox")?
            .map(str::to_owned)
            .unwrap_or_else(|| desk::mixer::id(app));
        if method == "sandbox.try" {
            crate::play::setup::try_mix(app, &id).map_err(refused)?;
            return Ok(json!({"queued":true,"sandbox":id}));
        }
        let apply = p.bool("apply")?;
        desk::mixer::open_at(app, &id, p.opt_str("mode")?, p.opt_str("row")?).map_err(refused)?;
        if apply {
            let setup = crate::play::setup::current(app)
                .patch(&json!({"sandbox":id}))
                .map_err(refused)?;
            crate::play::setup::set(app, setup).map_err(refused)?;
        }
        return Ok(json!({"applied":apply,"sandbox":desk::mixer::id(app)}));
    }
    if method == "hud.weapons" {
        if !desk::weapons_read(app).map_err(refused)? {
            return Ok(waits());
        }
        return Ok(
            json!({"weapons":app.sandbox_design.weapons.rows.iter().map(|r|json!({
            "game":GAMES[r.game],"path":r.path,"name":r.label,"review":r.review
        })).collect::<Vec<_>>()}),
        );
    }
    if method == "hud.design.close" {
        if desk::editing(app) {
            desk::exit(app);
        }
        return Ok(json!({"closed":true}));
    }
    if method == "hud.design" {
        let i = game(p.opt_str("game")?.unwrap_or(GAMES[app.sandbox_design.game]))?;
        let view = match p.opt_str("view")? {
            Some("weapons") => Mode::Weapons,
            Some("compare") => Mode::Compare,
            Some("design") => Mode::Design,
            None => match app.sandbox_design.mode {
                Mode::Compare => Mode::Compare,
                Mode::Weapons => Mode::Weapons,
                _ => Mode::Design,
            },
            _ => {
                return Err(err(
                    code::INVALID_PARAMS,
                    "Choose design, weapons or compare",
                ));
            }
        };
        let (size, centred) = window(p)?;
        let picture_request = p.opt_str("picture_view")?;
        let picture = match picture_request {
            Some("before") => Show::Before,
            Some("now") => Show::Now,
            Some("game") => Show::Game,
            Some("difference") => Show::Difference,
            Some(_) => return Err(err(code::INVALID_PARAMS, "Choose now, before, game or difference")),
            None => app.sandbox_design.picture_view,
        };
        if picture.of_game() && picture_request.is_some() {
            if view == Mode::Compare {
                return Err(refused("Game and Difference are available in Design and Weapons".into()));
            }
            if let Some(why) = desk::game_picture::off(app) {
                return Err(refused(why.into()));
            }
        }
        let follow = if p.has("follow") {
            let follow = p.bool("follow")?;
            if follow && view != Mode::Design {
                return Err(refused("Follow is available in HUD Design".into()));
            }
            if follow && app.hud_vitals().is_none() {
                return Err(refused("No player is available in the paired game".into()));
            }
            follow
        } else {
            view == Mode::Design && app.sandbox_design.follow_player
        };
        let hold = if p.has("hold") {
            let hold = p.bool("hold")?;
            if hold && view != Mode::Design {
                return Err(refused("Hold in game is available in HUD Design".into()));
            }
            if hold && let Some(why) = desk::hold_off(app) {
                return Err(refused(why.into()));
            }
            hold
        } else {
            view == Mode::Design && desk::editing(app) && app.sandbox_design.hold_in_game
        };
        let clip = playback(app, p)?;
        // Before the HUD is built, which takes seconds.
        hud::state_fits(app, p)?;
        if desk::open(app, view, i, p.opt_str("weapon")?).map_err(refused)? == Opens::Later {
            return Ok(waits());
        }
        hud::state(app, p)?;
        if let Some(change) = size {
            app.run_menus(change);
        }
        if let Some(value) = centred {
            app.shapes.centred = value;
        }
        if let Some(name) = p.opt_str("panel")? {
            desk::panel(app, name).map_err(refused)?;
        }
        if let Some(piece) = p.opt_str("piece")? {
            pick(app, piece)?;
        }
        app.sandbox_design.playback = clip;
        if picture_request.is_some() {
            let retake = app.sandbox_design.picture_view == picture;
            desk::game_picture::pick(app, picture, retake);
        }
        app.sandbox_design.follow_player = follow;
        app.sandbox_design.hold_in_game = hold;
        if let Some(file) = p.opt_str("out")? {
            let path = Path::new(file);
            super::docs::outside_git(path)?;
            if path.extension().is_none_or(|x| x != "png") {
                return Err(err(code::INVALID_PARAMS, "Choose a PNG file"));
            }
            desk::render(app, i, path).map_err(refused)?;
        }
    } else if !matches!(
        app.sandbox_design.mode,
        Mode::Design | Mode::Weapons | Mode::Compare
    ) {
        return Err(err(code::REFUSED, "Open a HUD with hud.design first"));
    }
    let i = app.sandbox_design.game;
    match method {
        "hud.design.set" => {
            if let Some(piece) = p.opt_str("piece")? {
                pick(app, piece)?;
            }
            let key = app
                .sandbox_design
                .pick
                .ok_or_else(|| err(code::REFUSED, "Pick a HUD piece: hud.design.set takes its name or ID as piece"))?;
            desk::pieces::edit(app, key, p.str("field")?, p.str("value")?).map_err(refused)?;
        }
        "hud.design.picture" => {
            let d = &app.sandbox_design.weapons;
            let path = d
                .selected
                .and_then(|i| d.rows.get(i))
                .ok_or_else(|| err(code::REFUSED, "Hold a weapon"))?
                .path
                .clone();
            let mut next = if p.bool("reset")? {
                weapons::Fit::default()
            } else {
                fit(weapons::fit(app), p.get("fit"))?
            };
            if let Some(file) = p.opt_str("png")? {
                desk::art::choose(app, &path, Path::new(file)).map_err(refused)?;
                next.source = "own".into();
            }
            weapons::adjust(app, next, false);
        }
        "hud.design.copy" => {
            let to = game(p.str("to")?)?;
            let whole = p.bool("whole")?;
            if let Some(piece) = p.opt_str("piece")? {
                pick(app, piece)?;
            }
            if app.sandbox_design.pick.is_none() {
                return Err(refused("Pick a piece to copy: hud.design.copy takes its name or ID as piece".into()));
            }
            if desk::open(app, Mode::Compare, i, None).map_err(refused)? == Opens::Later {
                return Ok(waits());
            }
            desk::compare::copy(app, i, to, whole).map_err(refused)?;
        }
        "hud.design.history" => {
            if !desk::step(app, !p.bool("redo")?) {
                return Err(err(code::REFUSED, "No edit in this view"));
            }
        }
        "hud.design.save" => desk::save(app).map_err(refused)?,
        _ => {}
    }
    let d = &app.sandbox_design;
    let (session, h) = d.sessions[i]
        .as_ref()
        .and_then(|s| Some((s, s.hud()?)))
        .ok_or_else(|| err(code::REFUSED, "No active HUD"))?;
    let (undo, redo) = desk::history(app);
    let panels = d.sessions[i]
        .as_ref()
        .into_iter()
        .flat_map(|s| {
            s.current
                .into_iter()
                .chain(s.with.iter().copied())
                .filter_map(move |id| s.entry(id))
        })
        .map(|e| &e.name)
        .collect::<Vec<_>>();
    Ok(json!({
        "playback":{"clip":d.playback.name(),"playing":d.playback.playing,"at":d.playback.at,"duration":d.playback.duration()},
        "size":app.menus.size.key(),"width":app.menus.window().size[0],"position":if app.shapes.centred {"centred"} else {"edges"},
        "view":match d.mode {Mode::Compare=>"compare",Mode::Weapons=>"weapons",_=>"design"},
        "picture_view":match d.picture_view {Show::Now=>"now",Show::Before=>"before",Show::Game=>"game",Show::Difference=>"difference"},
        "picture_state":desk::game_picture::state(app),
        "follow":d.follow_player,
        "hold":d.hold_in_game,
        "game":GAMES[i],"panel":h.name,"panels":panels,"piece":d.pick.map(id_of),
        "pieces":h.widgets.iter().map(|w|json!({"id":id_of(w.key),"name":w.name,"offset":w.offset(app.hud.state.mode),"dirty":session.is_unsaved(h.id, w)})).collect::<Vec<_>>(),
        "weapon":d.weapons.selected.map(|i|&d.weapons.rows[i].path),
        "fit":weapons::fit(app),"state":hud::state_json(&desk::playback::state(app)),"undo":undo,"redo":redo
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn playback_is_addressable_in_seconds_without_changing_the_manual_state() {
        let mut app = App::new();
        let base = app.hud.state.clone();
        let seek = json!({"playback":"hit","at":1.5});
        app.sandbox_design.playback = playback(&app, &P(&seek)).unwrap();
        assert!(!app.sandbox_design.playback.playing);
        let frame = hud::state_json(&desk::playback::state(&app));
        assert_eq!(frame["shield"], 0.0);
        for bad in [
            json!({"at":-0.1}),
            json!({"playback":"recharge","at":1.8}),
            json!({"playback":"typo"}),
            json!({"at":1,"playback":"stop"}),
        ] {
            let why = call(&mut app, "hud.design", &P(&bad)).unwrap_err();
            assert_eq!(why.code, code::INVALID_PARAMS);
            assert_eq!(app.sandbox_design.playback.at, 1.5);
        }
        app.sandbox_design.playback = playback(&app, &P(&json!({"playback":"stop"}))).unwrap();
        assert_eq!(desk::playback::state(&app), base);
    }

    #[test]
    fn preview_width_and_placement_use_the_menus_settings() {
        let mut app = App::new();
        for (request, width, centred) in [
            (json!({"size":"21:9","position":"edges"}), 1120, false),
            (json!({"width":1200,"position":"centred"}), 1200, true),
        ] {
            let (action, pin) = window(&P(&request)).unwrap();
            app.run_menus(action.unwrap());
            assert_eq!(app.menus.window().size, [width, 480]);
            assert_eq!(pin, Some(centred));
        }
        for request in [
            json!({"width":0}),
            json!({"width":640,"size":"21:9"}),
            json!({"size":"wide"}),
            json!({"position":"centre"}),
        ] {
            assert!(window(&P(&request)).is_err());
        }
    }

    #[test]
    fn fitting_patch_preserves_the_other_controls_and_rejects_bad_values() {
        let base = weapons::Fit {
            size: 85.0,
            ..Default::default()
        };
        let f = fit(base, Some(&json!({"place":[0,2],"same":true}))).unwrap();
        assert_eq!((f.size, f.place, f.same), (85.0, [0, 2], true));
        for v in [
            json!({"size":0}),
            json!({"turn":181}),
            json!({"source":"donor"}),
            json!({"typo":1}),
        ] {
            assert!(fit(f.clone(), Some(&v)).is_err());
        }
    }
    #[test]
    fn method_examples_are_json_and_closed_edits_are_refused() {
        let mut app = App::new();
        for m in Design.methods() {
            serde_json::from_str::<Value>(m.example).unwrap();
        }
        let response = Design
            .call(&mut app, "hud.design.save", &json!({}))
            .unwrap()
            .unwrap_err();
        assert_eq!(response.code, code::REFUSED);
        assert!(Design.call(&mut app, "hud.render", &json!({})).is_none());
    }
}

#[cfg(test)]
mod tour_tests {
    use super::*;
    use crate::api::Api;

    #[test]
    fn hud_compare_fixture_is_only_listed_in_isolated_studio() {
        let has_fixture = |api: Api| {
            api.methods().into_iter().any(|method| method.name == TOUR_HUD_COMPARE.name)
        };
        assert!(!has_fixture(Api::new()));
        assert!(has_fixture(Api::isolated()));
    }
}
