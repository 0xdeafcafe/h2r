//! World actor controls use the session's existing worker. The list is read on
//! demand and after handoff, never on the render path. One operation at a time
//! keeps a double-click from taking or returning a different body.
use agent_proto::{Phase, RpcError, possess as wire};
use serde_json::{Value, json};

use super::{Play, camera, link::Purpose, mode_switch::Stance, pair::Request};
use crate::App;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Op {
    Refresh,
    Possess(String),
    Release,
    Ability(String),
}

impl Op {
    fn call(&self, held: Option<&wire::Possessed>) -> (&'static str, Value) {
        match self {
            Self::Refresh => (wire::TARGETS, json!({})),
            Self::Possess(unit) => (wire::POSSESS, json!({"unit": unit})),
            Self::Release => (wire::RELEASE, json!({})),
            Self::Ability(id) => (wire::ABILITY, json!({"id": id, "unit": held.map(|p| &p.unit)})),
        }
    }
}

#[derive(Default, Debug)]
pub(crate) struct State {
    pub snapshot: Option<wire::Targets>,
    pub error: Option<String>,
    pending: Option<(u64, Op)>,
    sequence: u64,
    observed: bool,
    /// The target may leave the candidate list when it becomes the player.
    name: Option<String>,
}

impl State {
    pub fn clear(&mut self) {
        *self = Self {
            sequence: self.sequence,
            ..Default::default()
        };
    }

    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }

    pub fn held(&self) -> Option<&wire::Possessed> {
        self.snapshot.as_ref()?.possessed.as_ref()
    }

    pub fn label(&self) -> Option<&str> {
        let held = self.held()?;
        Some(self.name.as_deref().unwrap_or(&held.unit))
    }

    pub fn input_hint(&self) -> Option<String> {
        let snapshot = self.snapshot.as_ref()?;
        let mut parts = vec![self.label()?.to_owned()];
        parts.extend(
            snapshot
                .abilities
                .iter()
                .take(4)
                .enumerate()
                .map(|(index, ability)| format!("F{} {}", index + 6, ability.label)),
        );
        parts.push("F10 Return to player".to_owned());
        Some(parts.join(" · "))
    }

    pub fn status(&self) -> Value {
        json!({"busy":self.busy(), "error":self.error, "snapshot":self.snapshot})
    }

    fn start(&mut self, op: Op) -> u64 {
        self.sequence += 1;
        self.pending = Some((self.sequence, op));
        self.error = None;
        self.sequence
    }

    fn operation(&self, id: u64) -> Option<&Op> {
        self.pending.as_ref().filter(|p| p.0 == id).map(|p| &p.1)
    }

    fn accept(&mut self, snapshot: wire::Targets) {
        if self.held() != snapshot.possessed.as_ref() {
            self.name = snapshot.possessed.as_ref().and_then(|held| {
                self.snapshot
                    .iter()
                    .chain(std::iter::once(&snapshot))
                    .flat_map(|s| &s.targets)
                    .find(|t| t.unit == held.unit)
                    .map(|t| t.name.clone())
            });
            self.observed = false;
        }
        self.snapshot = Some(snapshot);
    }
}

const RESUME: &str = "Resume Play before driving a unit (P)";
const RECORDING: &str = "Release the actor in Cinematics before switching units";

pub(crate) fn request(app: &mut App, op: Op) -> Result<(), String> {
    let state = &app.pairing.possession;
    if state.busy() {
        return Err("Waiting for the game to answer the previous request".into());
    }
    let game = app.pairing.published.as_ref().ok_or("Start a game in Studio first")?;
    let read = op == Op::Refresh;
    match game["stance"].as_str() {
        Some("playing") => {}
        Some("edit") if read => {}
        Some("edit" | "session_paused") => return Err(RESUME.into()),
        _ => {
            return Err(game["stance_why"]
                .as_str()
                .unwrap_or("Start a game in Studio first")
                .into());
        }
    }
    if !read && (app.cinematics.possessed.is_some() || app.cinematics.take.is_some()) {
        return Err(RECORDING.into());
    }
    match &op {
        Op::Possess(unit) if !state.snapshot.iter().flat_map(|s| &s.targets).any(|t| t.unit == *unit) => {
            return Err("Choose a live unit from the refreshed list".into());
        }
        Op::Ability(id)
            if state.held().is_none() || !state.snapshot.iter().flat_map(|s| &s.abilities).any(|a| a.id == *id) =>
        {
            return Err("The current unit does not offer this ability".into());
        }
        Op::Release if state.held().is_none() => return Err("No unit is possessed".into()),
        _ => {}
    }
    let id = app.pairing.possession.start(op);
    app.pairing.requests.push(Request::Possession(id));
    Ok(())
}

impl Play {
    fn possession_error(&self, app: &mut App, why: String) {
        app.pairing.possession.pending = None;
        app.pairing.possession.error = Some(why.clone());
        app.error(format!("Possession: {why}"));
    }

    pub(super) fn possession_request(&self, app: &mut App, id: u64) {
        let Some(op) = app.pairing.possession.operation(id) else {
            return;
        };
        let (method, params) = op.call(app.pairing.possession.held());
        let read = *op == Op::Refresh;
        let ready = match self.stance(app) {
            Stance::Foreign(why) => Err(why),
            Stance::Edit if !read => Err(RESUME),
            Stance::SessionPaused => Err(RESUME),
            _ if self.figure_wait.is_some() => Err("Wait for the mode change to finish"),
            _ if self.status.as_ref().is_none_or(|s| s.at.phase != Phase::Gameplay) => Err("Wait for gameplay"),
            _ if !read && (app.cinematics.possessed.is_some() || app.cinematics.take.is_some()) => Err(RECORDING),
            _ => Ok(()),
        };
        if let Err(why) = ready.map_err(str::to_owned).and_then(|_| self.require_method(method)) {
            self.possession_error(app, why);
            return;
        }
        self.call(method, params, Purpose::Possession(id));
    }

    pub(super) fn possession_answer(&self, app: &mut App, id: u64, result: Result<Value, RpcError>) {
        let Some(op) = app.pairing.possession.operation(id).cloned() else {
            return;
        };
        let value = match result {
            Ok(value) => value,
            Err(error) => return self.possession_error(app, error.message),
        };
        let state = &mut app.pairing.possession;
        state.pending = None;
        match op {
            Op::Refresh => match serde_json::from_value(value) {
                Ok(answer) => state.accept(answer),
                Err(e) => self.possession_error(app, format!("Invalid unit list from the game: {e}")),
            },
            Op::Possess(_) | Op::Release | Op::Ability(_) => {
                if !matches!(op, Op::Ability(_)) && self.is_playing(app) {
                    app.pairing.view.choose(camera::Mode::Player, None);
                }
                // Re-read together. An action can itself change the list
                // (for example, turning camouflage on offers turning it off).
                let follow = app.pairing.possession.start(Op::Refresh);
                self.possession_request(app, follow);
            }
        }
    }

    /// A mirror can be behind the control reply. Wait for it to show this
    /// body before interpreting a later change as death, release or respawn.
    pub(super) fn observe_possession(&self, app: &mut App) {
        let state = &app.pairing.possession;
        let Some(held) = state.held() else { return };
        if state.busy() || state.error.is_some() || !self.is_playing(app) {
            return;
        }
        let Some(sample) = &app.pairing.shown else { return };
        let Some(player) = sample.players.iter().find(|p| p.local_user == Some(0)) else {
            return;
        };
        if player.unit == u32::from_str_radix(&held.unit, 16).ok() {
            app.pairing.possession.observed = true;
        } else if state.observed {
            app.pairing.possession.observed = false;
            let _ = request(app, Op::Refresh);
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::api::Api;
    use crate::play::{testing::fake::until, tests::paired_with, warm::PlayState};
    use agent::Access;
    use agent_proto::{Endpoint, sim::SessionKind};
    use std::sync::{Arc, Mutex};
    use studio_proto::{code, method::GAME_POSSESSION};

    #[test]
    fn a_late_target_list_cannot_cross_a_map_change() {
        let play = Play::new();
        let mut app = App::new();
        let before = app.pairing.possession.start(Op::Refresh);
        app.pairing.possession.clear();
        let after = app.pairing.possession.start(Op::Refresh);
        play.possession_answer(&mut app, before, Ok(json!({})));
        assert!(app.pairing.possession.busy());
        assert_eq!(app.pairing.possession.error, None);
        play.possession_answer(&mut app, after, Err(RpcError::new(-1, "no live player")));
        assert!(!app.pairing.possession.busy());
        assert_eq!(app.pairing.possession.error.as_deref(), Some("no live player"));
    }

    #[test]
    fn world_possession_is_scoped_to_play_and_refreshes_changed_abilities() {
        let record = Arc::new(Mutex::new(Vec::new()));
        let (_temp, game, mut app, mut play) = paired_with("puppet", "example", SessionKind::Local, |game| {
            let mut state = wire::Targets::default();
            let cloak = wire::Ability {
                id: "cloak".into(),
                label: "Cloak".into(),
            };
            state.targets.push(wire::Target {
                unit: "abcd1234".into(),
                name: "Elite".into(),
                team: 3,
                distance: 7.0,
                abilities: vec![cloak.clone()],
            });
            let shared = Arc::new(Mutex::new(state));
            for method in [wire::TARGETS, wire::POSSESS, wire::RELEASE, wire::ABILITY] {
                let (record, shared, cloak) = (record.clone(), shared.clone(), cloak.clone());
                let access = if method == wire::TARGETS {
                    Access::Read
                } else {
                    Access::Act
                };
                game.agent.add_method(method, access, move |params| {
                    record.lock().unwrap().push((method, params.clone()));
                    let mut state = shared.lock().unwrap();
                    match method {
                        wire::TARGETS => Ok(json!(&*state)),
                        wire::POSSESS => {
                            state.targets.clear();
                            state.possessed = Some(wire::Possessed {
                                player: "player.0".into(),
                                unit: params["unit"].as_str().unwrap().into(),
                                own: "00100001".into(),
                                actor: Some("1234abcd".into()),
                            });
                            state.abilities = vec![cloak.clone()];
                            Ok(json!(state.possessed))
                        }
                        wire::ABILITY => {
                            state.abilities = vec![wire::Ability {
                                id: "reveal".into(),
                                label: "Reveal".into(),
                            }];
                            Ok(params)
                        }
                        wire::RELEASE => {
                            state.possessed = None;
                            state.abilities.clear();
                            Ok(json!({"unit":"00100001"}))
                        }
                        _ => unreachable!(),
                    }
                });
            }
        });
        let mut api = Api::new();
        assert_eq!(
            api.call(&mut app, GAME_POSSESSION, json!({"op":"refresh"}))
                .unwrap_err()
                .code,
            code::REFUSED
        );
        assert_eq!(
            api.call(&mut app, GAME_POSSESSION, json!({"op":"possess","unit":"x"}))
                .unwrap_err()
                .code,
            code::INVALID_PARAMS
        );
        play.child_endpoint = Some(Endpoint::Unix(game.path.clone()));
        play.own_game = Some(("example".into(), true));
        play.child = Some(
            std::process::Command::new("/bin/sleep")
                .arg("30")
                .spawn()
                .unwrap()
                .into(),
        );
        app.pairing.play_state = PlayState::Playing;
        play.sim_paused = true;
        play.publish(&mut app);
        let wait = |play: &mut Play, app: &mut App| {
            until(play, app, "the possession reply", |_, app| {
                !app.pairing.possession.busy()
            });
            assert_eq!(app.pairing.possession.error, None);
        };
        api.call(&mut app, GAME_POSSESSION, json!({"op":"refresh"})).unwrap();
        wait(&mut play, &mut app);
        let take = json!({"op":"possess","unit":"ABCD1234"});
        assert_eq!(
            api.call(&mut app, GAME_POSSESSION, take.clone()).unwrap_err().code,
            code::REFUSED
        );
        play.sim_paused = false;
        play.publish(&mut app);
        assert!(request(&mut app, Op::Possess("bad00bad".into())).is_err());
        assert_eq!(api.call(&mut app, GAME_POSSESSION, take.clone()).unwrap()["busy"], true);
        assert_eq!(
            api.call(&mut app, GAME_POSSESSION, take).unwrap_err().code,
            code::REFUSED
        );
        wait(&mut play, &mut app);
        assert_eq!(app.pairing.possession.label(), Some("Elite"));
        assert_eq!(
            app.pairing.possession.input_hint().as_deref(),
            Some("Elite · F6 Cloak · F10 Return to player")
        );
        let ability = json!({"op":"ability","id":"cloak"});
        api.call(&mut app, GAME_POSSESSION, ability.clone()).unwrap();
        wait(&mut play, &mut app);
        let status = api.call(&mut app, GAME_POSSESSION, json!({"op":"status"})).unwrap();
        assert_eq!(status["snapshot"]["abilities"][0]["id"], "reveal");
        assert_eq!(
            api.call(&mut app, GAME_POSSESSION, ability).unwrap_err().code,
            code::REFUSED
        );
        api.call(&mut app, GAME_POSSESSION, json!({"op":"release"})).unwrap();
        wait(&mut play, &mut app);
        assert!(app.pairing.possession.held().is_none());
        assert_eq!(
            *record.lock().unwrap(),
            [
                (wire::TARGETS, json!({})),
                (wire::POSSESS, json!({"unit":"abcd1234"})),
                (wire::TARGETS, json!({})),
                (wire::ABILITY, json!({"id":"cloak","unit":"abcd1234"})),
                (wire::TARGETS, json!({})),
                (wire::RELEASE, json!({})),
                (wire::TARGETS, json!({})),
            ]
        );
    }
}
