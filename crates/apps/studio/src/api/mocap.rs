//! Acting a movement out for a character, as the Motion capture page has it:
//! `mocap.view` and `mocap.do` go through the same state as a press does
//! (`app::mocap`, docs/apps/studio/mocap.md). A call never turns the camera
//! on: only a person at the window does.

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, Provider, Reply, def, err};
use crate::App;
use crate::app::mocap::{Act, From, PARTS, Step, View, part_words, seen, take_words, unseen};

const VIEW: MethodDef = def(
    m::MOCAP_VIEW,
    "What the Motion capture page shows: the part of it in front, the camera or the video, what is seen of the person now, the takes with what is cleaned of the one in front, and the clip it becomes on the character's bones. Nothing changes, and no camera is turned on. Times are seconds from the start of the take",
    "{}",
    r#"{"name":"string (what it is kept as)","step":"set_up|record|clean_up|put_in","view":"side|over|you|character","cameras":"[{id,name}]|null (not looked for yet)","from":"string|null (the camera or the video)","looking":"boolean (it is on)","state":"idle|counting|recording","seconds":"number (recorded so far)","frames":"integer (recorded so far)","height":"number|null (metres)","measured":"boolean","sees":"{body,arms,legs_and_feet,unseen:string|null}|null (nobody is in view)","takes":"[{take,seconds,frames,note,best,pictures:boolean}]","take":"integer|null (in front)","head":"number (seconds of the take; in put_in of the clips it stands between)","long":"number (seconds of the same)","playing":"boolean","show":"both|after|before","pictures":"boolean (the pictures are kept in files)","clean":"{smooth_body,smooth_arms,smooth_head,keep_snap,plants:[{foot,from,to,hold,ease}]|null (as found),trim_start,trim_end,looping,join,stay_on_spot,left_hand,right_hand,limit_bends,keep_arms_out,fixes:[{part,at,to}] (put right by hand),settled}|null","clip":"{frames,guesses:[{guess,part,joint,from,to}],plants}|null","working":"boolean (the clip is being worked out: ask again)","character":"string|null","unmatched":"[string] (parts of a person he has no bone for)","over":"integer|null (the clip it takes the place of)","joined":"{replace,over,before,after,blend_in,blend_out,times,moves:upper|arms_and_head|arms,legs:yours|stance,on_grip,on_barrel,holding,also:[string]}","in_game":"{before,after,place:{set,action}|null,frames,was:integer|null,bytes,slides:number|null (metres a foot that is down slides),yours:boolean}|{why}","weapons":"[{path,name,class,type}]|null (being read, or not asked for)","classes":"[string] (what also takes)","off":"string|null (why it cannot be put in the game)","try_off":"string|null","put_back_off":"string|null","kept":"[string]|null","said":"string|null"}"#,
    "{}",
);

const DO: MethodDef = def(
    m::MOCAP_DO,
    "Do what a press on the Motion capture page does. `do` is open {name?} (one that is kept, or a new one); rename {name}; step {step}; cameras (look for them again); camera {id}; look {on:false} (turn it off); video {file} (makes a take of an MP4 or a MOV); record, stop, discard; take {take}; best {take}; remove {take}; clean {set} (any settings of clean in mocap.view, by name); height {height} (metres); looks_right {guess} (its number in clip.guesses); fix {part,at?,to} (a joint such as left_wrist, put at metres from the hips: right of the picture, up, towards the camera; at the playhead unless at says when); unfix {part,at?}; trim_to_action; show {show}; seek {at}; play {on}; pictures {keep:false} (take the files of the pictures away); over {clip} (the number of a clip of his, or null for a new one); join {set} (any settings of joined in mocap.view, by name); yours {yours} (look at it, or at the one it takes the place of); put (writes the clip into the package that is saved to); try (writes it and plays the open level with it); put_back (takes it out of the package); view {view}. Only a person turns the camera on: look {on:true} is refused, and record is too while it is off. Only a person keeps their pictures: pictures {keep:true} is refused. A video is read while the window draws",
    r#"{"do":"string","name?":"string|null","step?":"set_up|record|clean_up|put_in","id?":"string","on?":"boolean","file?":"string","take?":"integer","set?":"object","height?":"number","guess?":"integer","part?":"string","at?":"number","to?":"[number;3]","show?":"both|after|before","keep?":"boolean","yours?":"boolean","clip?":"integer|null","view?":"side|over|you|character"}"#,
    r#"{"did":"string"}"#,
    r#"{"do":"view","view":"over"}"#,
);

const BY_HAND: &str = "Only a person turns the camera on: press Turn on the camera on the page. A video needs no camera";
const KEEPS: &str = "Only a person keeps their pictures: tick Keep the pictures under Record on the page";

/// The clip among the game's, on the last part of the page alone: how it is
/// joined is worked out there.
fn in_game(app: &mut App) -> Value {
    if app.mocap.step != Step::PutIn {
        return Value::Null;
    }
    let (rig, joining) = match app.mocap_rig().and_then(|rig| Ok((rig, app.mocap_joining()?))) {
        Ok(both) => both,
        Err(why) => return json!({"why": why}),
    };
    let start = app.mocap.clean().and_then(|c| c.trim_start).unwrap_or(0.0);
    let name = |side: &Result<crate::app::mocap::put::Side, String>| side.as_ref().map_or_else(|why| json!({"why": why}), |s| json!(s.name));
    let was = app.mocap_replaced().map(|c| c.frames);
    let place = app.mocap_place().map(|(set, action)| json!({"set": set.to_string(), "action": action}));
    json!({
        "before": name(&joining.before),
        "after": name(&joining.after),
        "place": place,
        "frames": joining.clip.rotations.len(),
        "was": was,
        "bytes": joining.size(&rig).as_ref().ok(),
        "slides": joining.slides(&rig, start),
        "yours": !app.mocap.put.his,
    })
}

fn view(app: &mut App) -> Reply {
    let solved = app.mocap_solved();
    let unmatched: Vec<&str> = app.mocap_rig().map(|rig| rig.map.missing.iter().map(|p| part_words(*p)).collect()).unwrap_or_default();
    let off = app.mocap_put_off();
    let in_game = in_game(app);
    let over = app.mocap_replaced().map(|c| c.index);
    let (long, head) = (app.mocap_long(), app.mocap_head());
    let puts = app.mocap.step == Step::PutIn;
    let weapons = if puts { app.mocap_weapons() } else { None };
    let weapons = weapons.map(|all| all.map_or_else(|why| json!({"why": why}), |all| all.iter().map(|w| json!({"path": w.path, "name": w.name, "class": w.class, "type": w.kind})).collect()));
    let classes = if puts { app.mocap_classes() } else { Vec::new() };
    let (try_off, put_back_off) = (app.mocap_try_off(), app.mocap_put_back_off());
    let character = app.pose.character.as_ref().map(|c| c.name.clone());
    let bench = &app.mocap;
    let state = match bench.state() {
        mocap_desk::State::Idle => "idle",
        mocap_desk::State::Counting(_) => "counting",
        mocap_desk::State::Recording(_) => "recording",
    };
    let (seconds, frames) = bench.so_far();
    let sees = bench.live.as_ref().map(|frame| {
        let [body, arms, legs] = PARTS.map(|(_, joints)| seen(frame, joints));
        json!({"body": body, "arms": arms, "legs_and_feet": legs, "unseen": unseen(frame)})
    });
    let best = bench.edits.now().best;
    let takes: Vec<Value> = bench
        .takes()
        .map(|t| json!({"take": t.id, "seconds": t.length(), "frames": t.take.frames.len(), "note": take_words(&t.take), "best": best == Some(t.id), "pictures": !t.pictures.is_empty()}))
        .collect();
    let clip = solved.map(|s| {
        let guesses: Vec<Value> = s.guesses.iter().enumerate().map(|(n, g)| json!({"guess": n, "part": part_words(g.part), "joint": g.part, "from": g.from, "to": g.to})).collect();
        json!({"frames": s.rotations.len(), "guesses": guesses, "plants": s.plants})
    });
    Ok(json!({
        "name": bench.name,
        "step": bench.step,
        "view": View::of(bench.two.stand),
        "cameras": bench.cameras.as_ref().map(|all| all.iter().map(|c| json!({"id": c.id, "name": c.name})).collect::<Vec<_>>()),
        "from": bench.from.as_ref().map(From::name),
        "looking": bench.looking(),
        "state": state,
        "seconds": seconds,
        "frames": frames,
        "height": bench.height,
        "measured": bench.measured,
        "sees": sees,
        "takes": takes,
        "take": bench.take,
        "head": head,
        "long": long,
        "playing": bench.playing,
        "show": bench.show,
        "pictures": bench.edits.now().pictures,
        "clean": bench.clean(),
        "clip": clip,
        "working": bench.motion.working(),
        "character": character,
        "unmatched": unmatched,
        "over": over,
        "joined": bench.joined(),
        "in_game": in_game,
        "weapons": weapons,
        "classes": classes,
        "off": off,
        "try_off": try_off,
        "put_back_off": put_back_off,
        "kept": bench.kept,
        "said": bench.said.as_ref().map(|s| match s { Ok(s) | Err(s) => s }),
    }))
}

fn act(app: &mut App, params: &Value) -> Reply {
    let act: Act = serde_json::from_value(params.clone()).map_err(|e| err(code::INVALID_PARAMS, e.to_string()))?;
    let starts = match &act {
        Act::Look { on } => *on,
        Act::Record {} => !app.mocap.looking(),
        _ => false,
    };
    if starts {
        return Err(err(code::REFUSED, BY_HAND));
    }
    if matches!(act, Act::Pictures { keep: true }) {
        return Err(err(code::REFUSED, KEEPS));
    }
    // A part, or a video that is read, is seen on the page.
    if matches!(act, Act::Video { .. } | Act::Step { .. }) {
        app.mocap_show();
    }
    let did = app.mocap_act(&act).map_err(|e| err(code::REFUSED, e))?;
    Ok(json!({"did": did}))
}

/// The provider: what it works on is the app's.
pub struct Mocap;

impl Provider for Mocap {
    fn methods(&self) -> Vec<MethodDef> {
        vec![VIEW, DO]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        Some(match method {
            m::MOCAP_VIEW => view(app),
            m::MOCAP_DO => act(app, params),
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::Api;
    use crate::app::shell_tests::Temp;

    #[test]
    fn a_call_never_turns_the_camera_on() {
        let temp = Temp::new("mocap-api");
        let mut app = crate::app::shell_tests::app(&temp.0);
        let mut api = Api::new();
        for ask in [json!({"do": "record"}), json!({"do": "look", "on": true})] {
            assert_eq!(api.call(&mut app, m::MOCAP_DO, ask).unwrap_err().code, code::REFUSED);
        }
        assert!(!app.mocap.looking() && !app.mocap.busy());
        assert_eq!(api.call(&mut app, m::MOCAP_DO, json!({"do": "pictures", "keep": true})).unwrap_err().code, code::REFUSED);
    }

    #[test]
    fn what_is_done_is_what_is_seen() {
        let temp = Temp::new("mocap-api-view");
        let mut app = crate::app::shell_tests::app(&temp.0);
        let mut api = Api::new();
        api.call(&mut app, m::MOCAP_DO, json!({"do": "view", "view": "over"})).unwrap();
        api.call(&mut app, m::MOCAP_DO, json!({"do": "height", "height": 1.7})).unwrap();
        let shown = api.call(&mut app, m::MOCAP_VIEW, json!({})).unwrap();
        assert_eq!((&shown["view"], &shown["state"], &shown["step"]), (&json!("over"), &json!("idle"), &json!("set_up")));
        assert_eq!((&shown["measured"], &shown["takes"]), (&json!(false), &json!([])));
        assert_eq!(shown["off"], "Record a take first");
        assert_eq!(api.call(&mut app, m::MOCAP_DO, json!({"do": "dance"})).unwrap_err().code, code::INVALID_PARAMS);
        assert_eq!(api.call(&mut app, m::MOCAP_DO, json!({"do": "stop"})).unwrap_err().code, code::REFUSED);
    }
}
