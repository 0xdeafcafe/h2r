//! `vr.look`, `vr.comfort`, `vr.controls` and `vr.trial`
//! (docs/apps/studio/design/vr.md, "Calls"): the headset that is not there,
//! the dials of the VR tuning, the buttons, and a measurement of what is
//! saved beside what is set. The rest of the page's calls, and what lists
//! and runs these, is [`super::vr_desk`].

use std::time::Instant;

use serde_json::{Map, Value, json};
use studio_proto::{code, method as m};
use workspace::vr_tuning::{Act, Input, Place};

use super::vr_desk::{flag, invalid, number, object, refused};
use super::{MethodDef, P, Reply, def, err};
use crate::App;
use crate::app::vr_desk::dials::{DIALS, Dial, Kind, STARTS, dial, pointing, set_pointing};
use crate::app::vr_desk::wear::{Hand, Shows, Sticks};
use crate::play::pair::Request;
use crate::play::vr_editor::{EditorOp, KeysOp};

/// The longest walk of one call, in seconds.
const WALK_S: f32 = 10.0;
/// A step of it, as the simulation has them.
const STEP_S: f32 = 1.0 / 30.0;

pub(super) const METHODS: [MethodDef; 4] = [
    def(
        m::VR_LOOK,
        "The headset that is not there, in the open level, with no game: where it stands, how the head is and where the hands are, and what its lenses take in. Answers with how it stands; `level.view.shot` or `window.capture` has the picture. `stand` puts it at a place of the level in world units, or with \"world\" where the World's camera looks from; `heading_deg` faces it; `head` turns the head; `walk` pushes the sticks (-1 to 1) for `seconds` (at most 10), as the comfort dials have them; `hands` are metres ahead, left and up of where the head was centred; `rest` puts them back; `sit` lowers the head; `centre` is the Menu button held; `shows` nothing, menu or cutscene; `both` eyes or the left one; `hud` shows its place",
        r#"{"stand?":"[number,3]|world","heading_deg?":"number","head?":"{yaw_deg?:number,pitch_deg?:number}","walk?":"{ahead?:number,left?:number,turn?:number,seconds:number}","hands?":"{left?:{at?:[number,3],yaw_deg?:number,pitch_deg?:number},right?:object}","rest?":"boolean","sit?":"boolean","centre?":"boolean","shows?":"string","both?":"boolean","hud?":"boolean"}"#,
        r#"{"feet":"[number,3]|null","heading_deg":"number","head":"{yaw_deg,pitch_deg,over_m,eyes_m,held}","hands":"{left,right}","shows":"string","both":"boolean","hud":"boolean","left_on_gun":"number|null","eyes":"[{at,forward,up,lens}]"}"#,
        r#"{"head":{"yaw_deg":20},"shows":"menu"}"#,
    ),
    def(
        m::VR_COMFORT,
        "Read or change comfort, menu, HUD, lens and edge detail. Walking follows the head, stick turns are smooth and arms start at the shoulders. Centre density is read-only, null for a warped eye. `set` changes rows by id as one Undo step. `start` applies a named set. A solo game takes changes live and vr.save writes content/vr/tuning.vr.yaml",
        r#"{"set?":"{id:number|string}","start?":"string"}"#,
        r#"{"rows":"[{id,group,name,does,unit,ends,words,value,saved,off}]","starts":"[{id,name,does,on}]","fixed":"{walk_by,turn,arms,centre_ppd}","trouble":"string|null"}"#,
        r#"{"set":{"turn_rate_deg":90,"walk_deadband_deg":8}}"#,
    ),
    def(
        m::VR_CONTROLS,
        "What each button of the controllers does at `place`: foot, vehicle (any seat) or dual (a weapon in each hand); the last two name only what they have elsewhere than foot. `set` puts actions on inputs, one step of Undo: what was there goes to the button it leaves, or stays too with `both`; the input `nothing` takes an action off. `reset` puts one action back, or all with true. `listen` waits for the next press on the running game's controller for an action (REFUSED with no game; vr.editor.status `keys.listening`), `cancel` ends that. A solo game takes a change at once, and vr.save writes it",
        r#"{"place?":"string","set?":"{action:string}","both?":"boolean","reset?":"string|boolean","listen?":"string","cancel?":"boolean"}"#,
        r#"{"place":"string","actions":"[{id,name,does,input,own}]","inputs":"[string]","clashes":"[{input,actions}]","off":"[string]","changed":"boolean"}"#,
        r#"{"place":"vehicle","set":{"jump":"x"}}"#,
    ),
    def(
        m::VR_TRIAL,
        "Measure with the pacing and the tuning as content/vr has them, then as the page has them, by the same motion (vr.measure's), and show the second against the first. The runs are named As saved and As set. `stop` ends it. REFUSED with no game, or when nothing set differs from what is saved",
        r#"{"stop?":"boolean"}"#,
        r#"{"running":"string|null"}"#,
        "{}",
    ),
];

type Failed = agent_proto::RpcError;

/// A number of an object, when it has it.
fn within(of: &Map<String, Value>, key: &str) -> Result<Option<f32>, Failed> {
    of.get(key).filter(|v| !v.is_null()).map(|v| number(key, v)).transpose()
}

/// Every key of `of` is one of `known`.
fn only(name: &str, of: &Map<String, Value>, known: &[&str]) -> Result<(), Failed> {
    match of.keys().find(|k| !known.contains(&k.as_str())) {
        Some(k) => Err(invalid(format!("{name} has no {k}: {}", known.join(", ")))),
        None => Ok(()),
    }
}

fn hand_of(name: &str, from: Hand, v: &Value) -> Result<Hand, Failed> {
    let of = v.as_object().ok_or_else(|| invalid(format!("{name} is an object")))?;
    only(name, of, &["at", "yaw_deg", "pitch_deg"])?;
    let mut to = from;
    if let Some(at) = of.get("at") {
        to.at = super::params::vec3("at", at)?;
    }
    if let Some(v) = within(of, "yaw_deg")? {
        // Right of ahead is right.
        to.yaw = -v.to_radians();
    }
    if let Some(v) = within(of, "pitch_deg")? {
        to.pitch = v.to_radians().clamp(-1.55, 1.55);
    }
    Ok(to)
}

/// What `vr.look` puts, once every param read.
struct Asked {
    stand: Option<Option<[f32; 3]>>,
    heading: Option<f32>,
    head: [Option<f32>; 2],
    walk: Option<(Sticks, f32)>,
    hands: [Hand; 2],
    shows: Option<Shows>,
}

fn asked(app: &App, p: &P) -> Result<Asked, Failed> {
    let stand = match p.0.get("stand") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if s == "world" => Some(None),
        Some(v) => Some(Some(super::params::vec3("stand", v)?)),
    };
    let (head, walk, hands) = (object(p, "head")?, object(p, "walk")?, object(p, "hands")?);
    only("head", &head, &["yaw_deg", "pitch_deg"])?;
    only("walk", &walk, &["ahead", "left", "turn", "seconds"])?;
    only("hands", &hands, &["left", "right"])?;
    let walk = if walk.is_empty() {
        None
    } else {
        let push = |key| within(&walk, key).map(|v| v.unwrap_or(0.0).clamp(-1.0, 1.0));
        let seconds = within(&walk, "seconds")?.ok_or_else(|| invalid("walk needs seconds"))?;
        if !(0.0..=WALK_S).contains(&seconds) {
            return Err(invalid(format!("seconds is 0 to {WALK_S}")));
        }
        Some((Sticks { ahead: push("ahead")?, left: push("left")?, turn: push("turn")? }, seconds))
    };
    let mut to = app.vr_desk.wear.hands;
    for (n, name) in ["left", "right"].into_iter().enumerate() {
        if let Some(v) = hands.get(name) {
            to[n] = hand_of(name, to[n], v)?;
        }
    }
    let shows = p.opt_str("shows")?.map(|v| Shows::parse(v).ok_or_else(|| invalid("shows is nothing, menu or cutscene"))).transpose()?;
    Ok(Asked { stand, heading: p.opt_f32("heading_deg")?, head: [within(&head, "yaw_deg")?, within(&head, "pitch_deg")?], walk, hands: to, shows })
}

fn look(app: &mut App, p: &P) -> Reply {
    let to = asked(app, p)?;
    let [rest, sit, centre, both, hud] = ["rest", "sit", "centre", "both", "hud"].map(|key| flag(p, key));
    let (rest, sit, centre, both, hud) = (rest?, sit?, centre?, both?, hud?);
    match to.stand {
        Some(None) => app.vr_stand().map_err(refused)?,
        Some(Some(feet)) => {
            if !app.session.is_open() {
                return Err(refused("no level is open to stand in"));
            }
            let (world, heading) = (app.session.world_rev(), app.vr_desk.wear.heading);
            app.vr_desk.wear.stand(world, feet, heading);
        }
        None => {}
    }
    let wear = &mut app.vr_desk.wear;
    if let Some(on) = sit {
        wear.sit(on);
    }
    if let Some(v) = to.heading {
        wear.heading = v.to_radians();
    }
    if centre == Some(true) {
        wear.centre();
    }
    let [yaw, pitch] = to.head;
    if let Some(v) = yaw {
        wear.yaw = -v.to_radians();
    }
    if let Some(v) = pitch {
        wear.pitch = v.to_radians().clamp(-1.55, 1.55);
    }
    if rest == Some(true) {
        wear.rest();
    } else {
        // No further than an arm.
        wear.hands = to.hands;
        (0..2).for_each(|n| wear.move_hand(n, [0.0; 3]));
    }
    if let Some(shows) = to.shows {
        wear.show(shows);
    }
    (wear.both, wear.hud) = (both.unwrap_or(wear.both), hud.unwrap_or(wear.hud));
    if let Some((sticks, seconds)) = to.walk {
        if wear.feet.is_none() {
            return Err(refused("it stands nowhere yet: give stand"));
        }
        for _ in 0..(seconds / STEP_S).round() as usize {
            app.vr_walk(sticks, STEP_S);
        }
    }
    Ok(stands(app))
}

fn stands(app: &App) -> Value {
    let (desk, deg) = (&app.vr_desk, |v: f32| f64::from(v.to_degrees() * 100.0).round() / 100.0);
    let (wear, t) = (&desk.wear, &desk.tuning.now);
    let hand = |n: usize| json!({"at": wear.hands[n].at, "yaw_deg": deg(-wear.hands[n].yaw), "pitch_deg": deg(wear.hands[n].pitch)});
    let left = desk.hold.docs().and_then(|d| wear.gun(t, &d.grip).left);
    json!({
        "feet": wear.feet, "heading_deg": deg(wear.heading),
        "head": {"yaw_deg": deg(-wear.yaw), "pitch_deg": deg(wear.pitch), "over_m": wear.head_m, "eyes_m": wear.eyes_m(t), "held": wear.held_at(t)},
        "hands": {"left": hand(0), "right": hand(1)},
        "shows": wear.shows.id(), "both": wear.both, "hud": wear.hud, "left_on_gun": left,
        "eyes": wear.eyes(t).iter().map(|e| json!({"at": e.at, "forward": e.forward, "up": e.up, "lens": e.lens})).collect::<Vec<_>>(),
    })
}

/// A dial's value from its number, or from its word.
fn turned(d: &Dial, v: &Value) -> Result<f32, Failed> {
    match (d.kind, v.as_str()) {
        (Kind::Choice(words), Some(word)) => {
            let at = words.iter().position(|w| w.eq_ignore_ascii_case(word));
            at.map(|n| n as f32).ok_or_else(|| invalid(format!("{} is one of: {}", d.id, words.join(", "))))
        }
        _ => number(d.id, v),
    }
}

fn comfort(app: &mut App, p: &P) -> Reply {
    let set = object(p, "set")?;
    let desk = &mut app.vr_desk;
    if let Some(id) = p.opt_str("start")? {
        if !set.is_empty() {
            return Err(invalid("give one of set or start"));
        }
        desk.start_from(id).map_err(invalid)?;
    }
    if !set.is_empty() {
        let mut to = desk.tuning.now;
        for (d, v) in DIALS.iter().filter_map(|d| Some((d, set.get(d.id)?))) {
            if let Some(why) = desk.dial_off(d) {
                return Err(invalid(why));
            }
            to = d.put(&to, turned(d, v)?).map_err(invalid)?;
        }
        let mut menu = Vec::new();
        for (id, value) in set.iter().filter(|(id, _)| dial(id).is_none()) {
            menu.push((id.as_str(), number(id, value)?));
        }
        if !menu.is_empty() {
            set_pointing(&mut to, &menu).map_err(invalid)?;
        }
        desk.settle();
        let name = match set.keys().next().and_then(|id| dial(id)) {
            Some(d) if set.len() == 1 => format!("Set {}: {}", d.group.name().to_lowercase(), d.name.to_lowercase()),
            _ => "Set several of comfort".to_owned(),
        };
        desk.put_tuning(&name, to, false).map_err(invalid)?;
    }
    let (now, saved) = (&desk.tuning.now, &desk.tuning.saved);
    let mut rows: Vec<Value> = DIALS
        .iter()
        .map(|d| {
            let (unit, ends, words) = match d.kind {
                Kind::Number { unit, ends, .. } => (json!(unit), json!(ends), Value::Null),
                Kind::Choice(words) => (Value::Null, Value::Null, json!(words)),
            };
            json!({
                "id": d.id, "group": d.group.id(), "name": d.name, "does": d.does, "unit": unit, "ends": ends, "words": words,
                "value": d.of(now), "saved": d.of(saved), "off": desk.dial_off(d),
            })
        })
        .collect();
    rows.extend(pointing(now, saved).into_iter().map(|d| json!({
        "id": d.id, "group": "menu", "name": d.name, "does": d.does, "unit": d.unit,
        "ends": d.ends, "words": null, "value": d.value, "saved": d.saved, "off": null,
    })));
    let starts: Vec<Value> = STARTS.iter().map(|s| json!({"id": s.id, "name": s.name, "does": s.does, "on": s.is(now)})).collect();
    Ok(json!({
        "rows": rows, "starts": starts, "trouble": desk.live_trouble,
        "fixed": {"walk_by": "head", "turn": "smooth", "arms": "shoulders", "centre_ppd": desk.centre_ppd()},
    }))
}

fn act(id: &str) -> Result<Act, Failed> {
    Act::parse(id).ok_or_else(|| invalid(format!("no action {id}: {}", Act::ALL.map(Act::id).join(", "))))
}

fn controls(app: &mut App, p: &P) -> Reply {
    let place = p.opt_str("place")?.map(|v| Place::parse(v).ok_or_else(|| invalid("place is foot, vehicle or dual"))).transpose()?;
    let place = place.unwrap_or(app.vr_desk.place);
    let both = flag(p, "both")?.unwrap_or(false);
    let mut to = app.vr_desk.tuning.now.controls;
    let mut moved = Vec::new();
    for (id, v) in &object(p, "set")? {
        let input = v.as_str().and_then(Input::parse);
        let input = input.ok_or_else(|| invalid(format!("{id} goes on one of {}, nothing", Input::ALL.map(Input::id).join(", "))))?;
        moved.push((act(id)?, input));
    }
    let back = match p.0.get("reset") {
        None | Some(Value::Null | Value::Bool(false)) => None,
        Some(Value::Bool(true)) => Some(None),
        Some(Value::String(id)) => Some(Some(act(id)?)),
        Some(_) => return Err(invalid("reset is an action, or true for every one")),
    };
    let listen = p.opt_str("listen")?.map(act).transpose()?;
    if [!moved.is_empty(), back.is_some(), listen.is_some()].into_iter().filter(|on| *on).count() > 1 {
        return Err(invalid("give one of set, reset or listen"));
    }
    app.vr_desk.place = place;
    match moved.as_slice() {
        [] => {}
        [(act, input)] => app.vr_desk.put_button(place, *act, *input, both).map_err(invalid)?,
        several => {
            for (act, input) in several {
                if both {
                    to.put(place, *act, *input);
                } else {
                    to.swap(place, *act, *input);
                }
            }
            app.vr_desk.put_controls("Move several buttons", to).map_err(invalid)?;
        }
    }
    if let Some(which) = back {
        app.vr_desk.button_back(place, which).map_err(invalid)?;
    }
    if let Some(act) = listen {
        super::vr_desk::needs_game(app)?;
        super::game_link::enqueue(app, Request::VrEditor(EditorOp::Keys(KeysOp::Listen(place, act))))?;
    } else if flag(p, "cancel")? == Some(true) {
        super::game_link::enqueue(app, Request::VrEditor(EditorOp::Keys(KeysOp::Cancel)))?;
    }
    let desk = &app.vr_desk;
    let (all, keys) = (&desk.tuning.now.controls, desk.tuning.now.controls.at(place));
    let actions: Vec<Value> =
        Act::ALL.into_iter().map(|a| json!({"id": a.id(), "name": a.name(), "does": a.does(), "input": keys.get(a).id(), "own": all.is_own(place, a)})).collect();
    let ids = |acts: Vec<Act>| acts.into_iter().map(Act::id).collect::<Vec<_>>();
    let clashes: Vec<Value> = keys.clashes().into_iter().map(|(input, acts)| json!({"input": input.id(), "actions": ids(acts)})).collect();
    Ok(json!({
        "place": place.id(), "actions": actions, "inputs": Input::ALL.map(Input::id), "clashes": clashes, "off": ids(keys.off()),
        "changed": desk.tuning.controls_dirty(),
    }))
}

fn trial(app: &mut App, p: &P) -> Reply {
    let desk = &mut app.vr_desk;
    if flag(p, "stop")? == Some(true) {
        if desk.trial.is_some() && desk.frames.measuring() {
            let of = agent_proto_vr::VrStreamMeasureParams { stop: true, ..desk.frames.ask };
            desk.ask(crate::app::vr_desk::Ask::Measure(of));
        }
        desk.stop_trial();
    } else if desk.trial.is_none() {
        desk.begin_trial(Instant::now()).map_err(refused)?;
    }
    Ok(json!({"running": desk.trial.as_ref().map(|t| t.which().trim())}))
}

pub(super) fn run(app: &mut App, method: &str, p: &P) -> Reply {
    match method {
        m::VR_LOOK => look(app, p),
        m::VR_COMFORT => comfort(app, p),
        m::VR_CONTROLS => controls(app, p),
        m::VR_TRIAL => trial(app, p),
        _ => Err(err(code::METHOD_NOT_FOUND, format!("no method {method}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::vr_desk::tests::set;

    #[test]
    fn a_start_or_several_dials_are_one_step_and_fixed_choices_are_read_only() {
        let (_t, mut app, mut api) = set("vr-dials");
        let row = |v: &Value, id: &str| v["rows"].as_array().unwrap().iter().find(|r| r["id"] == id).unwrap().clone();
        let v = api.call(&mut app, m::VR_COMFORT, json!({"set": {"turn_rate_deg": 90, "walk_deadband_deg": 8}})).unwrap();
        assert_eq!((&row(&v, "walk_deadband_deg")["value"], &row(&v, "turn_rate_deg")["value"]), (&json!(8.0), &json!(90.0)));
        assert_eq!(v["fixed"], json!({"walk_by": "head", "turn": "smooth", "arms": "shoulders", "centre_ppd": 18.0}));
        api.call(&mut app, m::VR_UNDO, json!({})).unwrap();
        assert!(!app.vr_desk.tuning.dirty(), "both went back in one step");
        let v = api.call(&mut app, m::VR_COMFORT, json!({"start": "seated"})).unwrap();
        assert_eq!(v["starts"].as_array().unwrap().iter().find(|s| s["id"] == "seated").unwrap()["on"], true);
        let before = app.vr_desk.tuning;
        for bad in [
            json!({"set": {"walk_by": "the hand points", "turn_rate_deg": 180}}),
            json!({"set": {"walk_by": 1}}),
            json!({"set": {"turn_step_deg": 30}}),
            json!({"set": {"centre_ppd": 10}}),
            json!({"set": {"inset_ppd": 10}}),
            json!({"start": "wild"}),
            json!({"set": {"turn_rate_deg": 90}, "start": "gentle"}),
        ] {
            assert_eq!(api.call(&mut app, m::VR_COMFORT, bad.clone()).unwrap_err().code, code::INVALID_PARAMS, "{bad}");
            assert_eq!(app.vr_desk.tuning, before);
        }
    }

    #[test]
    fn both_trigger_thresholds_change_as_one_edit_or_neither_changes() {
        let (_t, mut app, mut api) = set("vr-menu-press");
        let before = app.vr_desk.tuning;
        let play = json!({"set":{"trigger_press":0.85,"trigger_release":0.7}});
        let v = api.call(&mut app, m::VR_COMFORT, play).unwrap();
        assert_eq!(app.vr_desk.tuning.now.menu.trigger_release, 0.7);
        let rows = v["rows"].as_array().unwrap();
        for id in ["trigger_press", "trigger_release"] {
            assert!(rows.iter().any(|r| r["id"] == id));
        }
        let after = app.vr_desk.tuning;
        for id in ["cursor_deg", "smooth_ms", "fast_dps", "press_hold_ms", "resume_deg", "stick_threshold"] {
            assert!(!rows.iter().any(|r| r["id"] == id));
            let bad = json!({"set":{(id):1.0, "trigger_release":0.5}});
            assert!(api.call(&mut app, m::VR_COMFORT, bad).is_err());
            assert_eq!(app.vr_desk.tuning, after);
        }
        let bad = json!({"set":{"trigger_press":0.65,"turn_rate_deg":90}});
        assert!(api.call(&mut app, m::VR_COMFORT, bad).is_err());
        api.call(&mut app, m::VR_UNDO, json!({})).unwrap();
        assert_eq!(app.vr_desk.tuning, before);
    }

    #[test]
    fn a_vehicle_gets_a_button_of_its_own_and_both_makes_a_clash() {
        let (_t, mut app, mut api) = set("vr-buttons");
        let v = api.call(&mut app, m::VR_CONTROLS, json!({"place": "vehicle", "set": {"jump": "x"}})).unwrap();
        let of = |v: &Value, id: &str| v["actions"].as_array().unwrap().iter().find(|a| a["id"] == id).unwrap().clone();
        assert_eq!((&of(&v, "jump")["input"], &of(&v, "jump")["own"], &of(&v, "flashlight")["input"]), (&json!("x"), &json!(true), &json!("a")));
        let v = api.call(&mut app, m::VR_CONTROLS, json!({"place": "foot", "set": {"jump": "b"}, "both": true})).unwrap();
        assert_eq!(v["clashes"], json!([{"input": "b", "actions": ["jump", "reload"]}]));
        let v = api.call(&mut app, m::VR_CONTROLS, json!({"reset": true})).unwrap();
        assert_eq!((&v["clashes"], &v["changed"]), (&json!([]), &json!(true)), "the vehicle keeps its own");
        for bad in [json!({"set": {"jump": "nose"}}), json!({"set": {"fly": "a"}}), json!({"place": "boat"}), json!({"set": {"jump": "a"}, "reset": true})] {
            assert_eq!(api.call(&mut app, m::VR_CONTROLS, bad.clone()).unwrap_err().code, code::INVALID_PARAMS, "{bad}");
        }
        app.vr_desk.frames.follow(None);
        assert_eq!(api.call(&mut app, m::VR_CONTROLS, json!({"listen": "jump"})).unwrap_err().code, code::REFUSED);
    }

    #[test]
    fn the_head_and_the_hands_are_put_with_no_level_and_no_game() {
        let (_t, mut app, mut api) = set("vr-look");
        let v = api.call(&mut app, m::VR_LOOK, json!({"head": {"yaw_deg": 30}, "hands": {"right": {"at": [0.4, -0.1, -0.2]}}, "shows": "menu", "both": false})).unwrap();
        assert_eq!((&v["head"]["yaw_deg"], &v["shows"], v["eyes"].as_array().unwrap().len()), (&json!(30.0), &json!("menu"), 1));
        assert!((v["hands"]["right"]["at"][0].as_f64().unwrap() - 0.4).abs() < 1e-3);
        let v = api.call(&mut app, m::VR_LOOK, json!({"hands": {"right": {"at": [9, 0, 0]}}})).unwrap();
        assert!(v["hands"]["right"]["at"][0].as_f64().unwrap() < 1.0, "no further than an arm");
        for bad in [json!({"head": {"roll_deg": 3}}), json!({"walk": {"ahead": 1}}), json!({"walk": {"seconds": 60}}), json!({"shows": "nose"})] {
            assert_eq!(api.call(&mut app, m::VR_LOOK, bad.clone()).unwrap_err().code, code::INVALID_PARAMS, "{bad}");
        }
        for none in [json!({"stand": "world"}), json!({"stand": [0, 0, 0]}), json!({"walk": {"ahead": 1, "seconds": 1}})] {
            assert_eq!(api.call(&mut app, m::VR_LOOK, none.clone()).unwrap_err().code, code::REFUSED, "{none}");
        }
    }

    #[test]
    fn a_trial_needs_a_game_and_something_set() {
        let (_t, mut app, mut api) = set("vr-trial-call");
        assert_eq!(api.call(&mut app, m::VR_TRIAL, json!({})).unwrap_err().code, code::REFUSED);
        api.call(&mut app, m::VR_PACING, json!({"set": {"window": 3}})).unwrap();
        assert_eq!(api.call(&mut app, m::VR_TRIAL, json!({})).unwrap()["running"], "as saved");
        assert_eq!(api.call(&mut app, m::VR_TRIAL, json!({"stop": true})).unwrap()["running"], Value::Null);
        app.vr_desk.frames.follow(None);
        assert_eq!(api.call(&mut app, m::VR_TRIAL, json!({})).unwrap_err().code, code::REFUSED);
    }
}
