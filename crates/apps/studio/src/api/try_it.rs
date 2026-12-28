//! `preview.try`, `.do`, `.stop` and `.state`: a tag tried in Studio's own
//! game, as the tag page's Drive, Fire and Damage do (`play/try_it.rs`;
//! docs/apps/studio/design/tags.md, "Trying it in the game").
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::game_link::need_window;
use super::tag_fields::resolve;
use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::tag_api;
use crate::play::try_it::{self, Kind, Op, Part, Place};

/// The provider.
#[derive(Default)]
pub struct TryIt;

const STATE: &str = r#"{"on":"boolean","as":"drive|fire|damage|null","tag":"string|null","place":"range|level","effects":"boolean (remembered range switch)","range_effects":"off|glow|full (active or next trial)","phase":"still|starting|running|stopping","ready":"boolean (setup is complete and the pane, if open, has its first frame)","busy":"string|null (what it waits for)","stage":"boolean (the ramp, slope and drop stand)","body":"number|null (remaining body fraction)","shield":"number|null (remaining shield fraction)","thing":"string|null (the object in the game)","speed":"number|null (world units per second)","speed_tick":"integer|null","seats":"[string]","seat":"string|null","holds":"string|null (the weapon handed over)","keys":"boolean (the keyboard drives it)","restart":"string|null (why a restart is needed)","why":"string|null (why the last one ended, or what could not be done)","starting":"string|null (what a starting try is waiting for)"}"#;

const METHODS: &[MethodDef] = &[
    def(
        m::PREVIEW_TRY,
        "Try a tag in ick's own game. Drive a vehicle, fire a weapon (or the first weapon of the level that fires a projectile or shows an effect), or shoot at a vehicle, a biped, a crate or a model to see its damage. Use the Range or the open level. Studio remembers the place and range effects when it accepts the request. The initial choice is Range with effects on. Answers at once. Read preview.state for readiness or failure. Use input.pad on the game's own socket to drive it",
        r#"{"tag":"string","as?":"drive|fire|damage (default: the first its kind has)","seat?":"string (drive: a seat's label, default the first)","place?":"range|level (default: the remembered place)","effects?":"boolean (remember Ground and Chief effects for the Range, initially true)"}"#,
        STATE,
        r#"{"tag":"vehi:invented\\cart"}"#,
    ),
    def(
        m::PREVIEW_DO,
        "Do something to the tag preview.try is trying. start_over makes a new one at the start. For a vehicle being driven: upright turns it back on its wheels where it is, seat changes seat, and start, ramp, slope and drop put it there. For the others: hold hands over another weapon of the level. Refused until preview.state is ready",
        r#"{"do":"start_over|upright|seat|start|ramp|slope|drop|hold","seat?":"string (seat)","weapon?":"string (hold: a weap tag)"}"#,
        STATE,
        r#"{"do":"ramp"}"#,
    ),
    def(m::PREVIEW_STOP, "Cancel setup, close the range game or restore the player, camera and Edit or Play mode in the open level. With nothing starting or running it does nothing", "{}", STATE, "null"),
    def(m::PREVIEW_STATE, "The place, phase, readiness and any reason a try ended or needs a restart", "{}", STATE, "null"),
];

impl Provider for TryIt {
    fn methods(&self) -> Vec<MethodDef> {
        METHODS.to_vec()
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            m::PREVIEW_TRY => start(app, &p),
            m::PREVIEW_DO => act(app, &p),
            m::PREVIEW_STOP => stop(app),
            m::PREVIEW_STATE => Ok(try_it::wire(app)),
            _ => return None,
        })
    }
}

fn invalid(why: impl Into<String>) -> agent_proto::RpcError {
    err(code::INVALID_PARAMS, why)
}

/// Leaves it for the next frame. The answer is not ready: the frame has not
/// taken it.
fn ask(app: &mut App, op: Op) -> Reply {
    try_it::request(app, op).map_err(|why| err(code::REFUSED, why))?;
    let mut out = try_it::wire(app);
    out["ready"] = json!(false);
    Ok(out)
}

fn start(app: &mut App, p: &P) -> Reply {
    need_window(app)?;
    let place = p
        .opt_str("place")?
        .map(|id| Place::parse(id).ok_or_else(|| invalid("place: range or level")))
        .transpose()?;
    let tag = resolve(app, p)?;
    let group = app.tags.tag(tag).ok_or_else(|| err(code::REFUSED, "the open level does not have it"))?.group;
    let can = Kind::of(group);
    let kind = match p.opt_str("as")? {
        Some(id) => Kind::parse(id).ok_or_else(|| invalid("as: drive, fire or damage"))?,
        None => *can.first().ok_or_else(|| err(code::REFUSED, "a vehicle, a weapon, a projectile, an effect, a biped, a crate or a model is tried in the game"))?,
    };
    let seat = p.opt_str("seat")?.map(str::to_owned);
    if seat.is_some() && kind != Kind::Drive {
        return Err(invalid("seat: only a vehicle that is driven has one"));
    }

    let previous = app.pairing.trial_options;
    if p.has("effects") {
        app.pairing.trial_options.effects = p.bool("effects")?;
    }
    if let Some(place) = place {
        app.pairing.trial_options.place = place;
    }
    let answer = ask(app, Op::Try { kind, tag, seat });
    if answer.is_err() {
        app.pairing.trial_options = previous;
    }
    answer
}

fn stop(app: &mut App) -> Reply {
    let state = try_it::wire(app);
    if state["phase"] == "still" {
        Ok(state)
    } else {
        ask(app, Op::Stop)
    }
}

fn act(app: &mut App, p: &P) -> Reply {
    need_window(app)?;
    let op = match p.str("do")? {
        "start_over" => Op::Again,
        "upright" => Op::Upright,
        "seat" => Op::Seat(p.str("seat")?.to_owned()),
        "hold" => {
            let want = json!(p.str("weapon")?);
            Op::Hold(tag_api::lookup(&app.tags, &want).map_err(|e| invalid(format!("weapon: {e}")))?)
        }
        other => match Part::ALL.into_iter().find(|part| part.id() == other) {
            Some(part) => Op::Go(part),
            None => return Err(invalid("do: start_over, upright, seat, start, ramp, slope, drop or hold")),
        },
    };
    ask(app, op)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::Api;
    use crate::app::tag_tests;
    use crate::play::{Play, pair::Request, testing::Temp};

    fn editor(name: &str) -> (Temp, App) {
        let temp = Temp::new(name);
        let (mut app, ..) = tag_tests::app(&temp.0);
        app.pairing.link = Some(Play::new().link_view(&app).into());
        app.pairing.published = Some(json!({"stance": "edit"}));
        (temp, app)
    }

    fn fire() -> Request {
        Request::Try(Op::Try { kind: Kind::Fire, tag: tag_tests::weap_id(), seat: None })
    }

    #[test]
    fn preview_try_remembers_an_accepted_place() {
        let (_temp, mut app) = editor("preview-place");
        let mut api = Api::new();
        let tag = format!("{:#010x}", tag_tests::weap_id().0);

        let still = api.call(&mut app, m::PREVIEW_STATE, json!({})).unwrap();
        assert_eq!(still["place"], "range");
        assert_eq!(still["effects"], true);
        assert_eq!(still["phase"], "still");
        assert_eq!(still["restart"], Value::Null);

        let start = api.call(&mut app, m::PREVIEW_TRY, json!({"tag": tag, "place": "level"})).unwrap();
        assert_eq!(start["place"], "level");
        assert_eq!(start["effects"], true);
        assert_eq!(start["range_effects"], "off");
        assert_eq!(start["phase"], "starting");
        assert_eq!(start["ready"], false);
        assert_eq!(app.pairing.trial_options.place, Place::Level);
        assert_eq!(app.pairing.requests, vec![fire()]);

        let stopped = api.call(&mut app, m::PREVIEW_STOP, json!({})).unwrap();
        assert_eq!(stopped["phase"], "still");
        assert!(app.pairing.requests.is_empty());
        let again = api.call(&mut app, m::PREVIEW_TRY, json!({"tag": tag})).unwrap();
        assert_eq!(again["place"], "level");
        assert_eq!(app.pairing.trial_options.place, Place::Level);
        assert_eq!(app.pairing.requests, vec![fire()]);
    }

    #[test]
    fn only_a_successful_try_changes_the_range_switch() {
        let (_temp, mut app) = editor("preview-effects");
        let mut api = Api::new();
        let tag = format!("{:#010x}", tag_tests::weap_id().0);
        let bad = api.call(&mut app, m::PREVIEW_TRY, json!({"tag": tag, "effects": "yes"})).unwrap_err();
        assert_eq!(bad.code, code::INVALID_PARAMS);
        assert!(app.pairing.trial_options.effects);
        let off = api.call(&mut app, m::PREVIEW_TRY, json!({"tag": tag, "effects": false})).unwrap();
        assert_eq!(off["range_effects"], "off");
        assert_eq!(off["effects"], false);
        let busy = api.call(&mut app, m::PREVIEW_TRY, json!({"tag": tag, "effects": true})).unwrap_err();
        assert_eq!(busy.code, code::REFUSED);
        api.call(&mut app, m::PREVIEW_STOP, json!({})).unwrap();
        let still = api.call(&mut app, m::PREVIEW_STATE, json!({})).unwrap();
        assert_eq!(still["effects"], false);
    }

    #[test]
    fn invalid_or_refused_tries_keep_the_previous_place() {
        let (_temp, mut app) = editor("preview-refused-place");
        let mut api = Api::new();
        app.pairing.trial_options.place = Place::Level;
        let tag = format!("{:#010x}", tag_tests::weap_id().0);

        for place in [json!("elsewhere"), json!(42)] {
            let e = api.call(&mut app, m::PREVIEW_TRY, json!({"tag": tag, "place": place})).unwrap_err();
            assert_eq!(e.code, code::INVALID_PARAMS);
            assert!(e.message.contains("place"));
        }

        let e = api.call(&mut app, m::PREVIEW_TRY, json!({"tag": tag, "as": "drive", "place": "range"})).unwrap_err();
        assert_eq!(e.code, code::REFUSED);
        assert_eq!(app.pairing.trial_options.place, Place::Level);
        assert!(app.pairing.requests.is_empty());
    }

    #[test]
    fn preview_stop_cancels_a_try_waiting_for_the_game() {
        let mut app = App::new();
        let mut api = Api::new();
        app.pairing.play_due = Some((app.session.world_rev(), fire()));
        app.pairing.requests.push(Request::Play);

        let stopped = api.call(&mut app, m::PREVIEW_STOP, json!({})).unwrap();
        assert_eq!(stopped["phase"], "still");
        assert!(app.pairing.play_due.is_none());
        assert_eq!(app.pairing.requests, vec![Request::Play]);
    }

    #[test]
    fn preview_stop_is_accepted_during_setup() {
        let mut app = App::new();
        let mut api = Api::new();
        app.pairing.trying.on = Some((Kind::Fire, tag_tests::weap_id()));
        app.pairing.trying.busy = Some("Setting up");

        let stopping = api.call(&mut app, m::PREVIEW_STOP, json!({})).unwrap();
        assert_eq!(stopping["ready"], false);
        assert_eq!(app.pairing.requests, vec![Request::Try(Op::Stop)]);
    }

    #[test]
    fn preview_state_distinguishes_setup_from_running_and_stopping() {
        let mut app = App::new();
        let mut api = Api::new();
        app.pairing.trying.on = Some((Kind::Fire, tag_tests::weap_id()));
        app.pairing.trying.place = Place::Level;

        let starting = api.call(&mut app, m::PREVIEW_STATE, json!({})).unwrap();
        assert_eq!(starting["phase"], "starting");
        assert_eq!(starting["ready"], false);

        app.pairing.trying.live = true;
        app.pairing.trying.restart = Some("The tag changed".into());
        let running = api.call(&mut app, m::PREVIEW_STATE, json!({})).unwrap();
        assert_eq!(running["phase"], "running");
        assert_eq!(running["place"], "level");
        assert_eq!(running["ready"], true);
        assert_eq!(running["restart"], "The tag changed");

        app.pairing.trying.leaving = true;
        app.pairing.trying.why = Some("The level was closed".into());
        let stopping = api.call(&mut app, m::PREVIEW_STATE, json!({})).unwrap();
        assert_eq!(stopping["phase"], "stopping");
        assert_eq!(stopping["ready"], false);
        assert_eq!(stopping["why"], "The level was closed");
    }
}
