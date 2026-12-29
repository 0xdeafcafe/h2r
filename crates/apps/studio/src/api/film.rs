//! Short films, as their pages have them: `film.state`, `film.do` and
//! `film.render` go through the same edits and acts as a press does
//! (`app::film`, docs/apps/studio/short-film.md). A call never turns the
//! microphone on: only a person at the window does.

use film_desk::{Edit, laid};
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, Provider, Reply, def, err};
use crate::App;
use crate::app::film::found::{Body, Found};
use crate::app::film::{ACTS, Act};

const STATE: MethodDef = def(
    m::FILM_STATE,
    "The short film that is open and what its pages show: every person, prop, light, shot, line, sound and title with its number, what is picked, the playhead, how the video is made and the videos that are done. With no film open, the three things picked for a new one. `found` with a search lists people, props and sounds of the disc by the names film.do takes. Each look of a body is a person of its own, whose `model` is bipd:path or bipd:path#variant as a draft takes it. The lists get longer while the levels are read. Times are seconds, places world units, facings radians. Nothing changes",
    r#"{"find?":"string|null (words in the name of a person, a prop or a sound of the disc)"}"#,
    r#"{"film":"object|null (the film, without the samples of its recordings)","file":"string|null","unsaved":"boolean","draft":"{name,seconds,backdrop,who,what}|null (with no film open)","start_off":"string|null (why a new film cannot be started)","part":"stage|talk|cameras|video|null","see":"stage|shot|both|face|null","head":"number|null","playing":"boolean","picked":"integer|null","shots":"[{shot,name,from,to}]","files":"[string]","found":"{people:[{model,name,who (as add_person takes it)}],props:[{model,name,who}],sounds:[{sound,name}],levels:[string],reading:string|null}","recording":"{line,seconds}|null","voices":"[{voice,name}]","make":"{best,shape,size,fps,subtitles,sound}","video":"{name,path,state:waiting|drawing|done|failed,frame,frames,why}|null","videos":"[{path,bytes,frames}]","said":"string|null"}"#,
    "{}",
);

const DO: MethodDef = def(
    m::FILM_DO,
    "Do what a press on the short film pages does; `do` says what and the other fields go with it. To begin: draft {name?,seconds?,backdrop?,who?:[person],what?} (a person is bipd:path, or bipd:path#variant for one look of that body: bipd:objects/characters/marine/marine#johnson), start, open {name}, new, save. To look: part {part}, see {see}, go {at}, play {on?}, loop {on}, speed {speed}, snap {on}, pick {id}, listen {sound}, quiet. People and things: add_person {who:{name,model,map,variant,head_height,idle,walk,dance},at?}, add_prop {name,model,map?,variant?,at?}, add_light, rename {id,name}, remove {id}, put {id,at,facing?} (degrees), size {id,scale}, light {id,colour?,strength?,reach?}. What they do: play {person,animation,from,to}, walk {person,to,from}, looks_at {person,target,from,to}, hand_on {person,hand,target,from,to}, hug {person,other,from,to}, face {person,face,from,to}, action {person,n,from,to}, remove_action {person,n}, nods and blinks {person,on}. Talk: add_line {person,at}, line {id,set}, line_span {id,from,to}, line_sound {id,source,seconds,text?}, say {line}, voice {person,voice}, take and remove_take {id,take}, stop_record. Cameras: add_shot {kind,at}, shoot_from {camera,at}, move_shot {id,from}, shot_ends {id,at}, cut_here {at}, cut_for_me, shot {id,set}, aim {id,camera}. Sound and words: add_sound {source,at,seconds}, add_music {source,seconds}, sound {id,from,to,trims}, loudness {id,gain}, add_title {text,at}, title {id,text?,from?,to?}. The film: name {name}, length {seconds}, backdrop {backdrop}, look {look}, black_bars, subtitles and cuts_on_words {on}, starts and ends {with}. all {edits} makes several changes one step of undo. The video: make {set}, stop_render, play_video {n}, show_video {n}. record is refused: only a person at the window turns the microphone on. Undo and redo are the window's own commands",
    r#"{"do":"string","name?":"string","seconds?":"number","backdrop?":"object","who?":"[string]|object","what?":"two_people_talking|someone_walks_in|a_dance|nothing","part?":"stage|talk|cameras|video","see?":"stage|shot|both|face","at?":"number|[number,number,number]","on?":"boolean","speed?":"number","id?":"integer|null","sound?":"string","line?":"integer","person?":"integer","voice?":"string","set?":"object","n?":"integer","model?":"string","map?":"string|null","variant?":"string|null","facing?":"number|null","scale?":"number","colour?":"[number,number,number]","strength?":"number","reach?":"number","animation?":"object","from?":"number","to?":"number|[number,number,number]","target?":"object|null","hand?":"left|right","other?":"integer","face?":"neutral|happy|angry|surprised","kind?":"wide|both|over_shoulder|reverse_shoulder|close_up|push_in|from_below|follow","camera?":"object","source?":"object","text?":"string|null","take?":"integer","trims?":"boolean","gain?":"number","look?":"studio|spooky|sunset|disco","with?":"nothing|black","edits?":"[object]"}"#,
    r#"{"did":"string","picked":"integer|null (what was added is picked)"}"#,
    r#"{"do":"draft","seconds":8}"#,
);

const RENDER: MethodDef = def(
    m::FILM_RENDER,
    "Make the video of the short film that is open, an MP4 with its films in the data folder, as Make the video does. `set` changes how it is made first. It is drawn while the window or the headless server runs: ask film.state for `video` until its state is done or failed. The film can be changed meanwhile. film.do stop_render stops it. Nothing is sent anywhere",
    r#"{"set?":"{best?:boolean,shape?:wide|square|tall,size?:720|1080|2160,fps?:30|60,subtitles?:boolean,sound?:boolean}|null"}"#,
    r#"{"did":"string","video":"{name,path,state,frame,frames,why}|null"}"#,
    "{}",
);

const BY_HAND: &str = "Only a person turns the microphone on: press Record on the Talk page. A line can also be typed for a voice that was taught here, or be a sound of the game";
/// The most of each kind a search answers with.
const FOUND: usize = 60;

/// The video that is made now, or the last one.
fn video(app: &App) -> Value {
    let videos = &app.film.videos;
    if videos.waiting() {
        return json!({"name": null, "path": null, "state": "waiting", "frame": 0, "frames": 0, "why": null});
    }
    let Some(now) = &videos.now else { return Value::Null };
    let (frame, frames) = now.progress.as_ref().map_or((0, 0), |p| (p.frame, p.frames));
    let (state, why) = match &now.ended {
        None => ("drawing", None),
        Some(Ok(_)) => ("done", None),
        Some(Err(why)) => ("failed", Some(why)),
    };
    json!({"name": now.name, "path": now.path, "state": state, "frame": frame, "frames": frames, "why": why})
}

fn state(app: &mut App, params: &Value) -> Reply {
    let find = match params.get("find") {
        None | Some(Value::Null) => None,
        Some(Value::String(words)) => Some(words.to_lowercase()),
        Some(_) => return Err(err(code::INVALID_PARAMS, "find is words to search for")),
    };
    app.film_found();
    // With no window there are no frames to tell how far the video is.
    app.film_videos_tick();
    let start_off = if app.film.desk.is_none() { app.film_start_off() } else { None };
    let voices: Vec<Value> = app.film_voices().into_iter().map(|(id, name)| json!({"voice": id, "name": name})).collect();
    let files = app.film_names();
    let bench = &app.film;
    let has = |name: &str, path: &str| find.as_ref().is_some_and(|f| f.split_whitespace().all(|w| name.to_lowercase().contains(w) || path.to_lowercase().contains(w)));
    let bodies = |all: &[Body]| -> Vec<Value> {
        let rows = find.as_ref().map(|f| Found::matching(all, f)).unwrap_or_default();
        rows.into_iter().take(FOUND).map(|b| json!({"model": b.key(), "name": b.name, "who": b.cast()})).collect()
    };
    let sounds: Vec<Value> = bench.found.sounds.iter().filter(|s| has(&s.name, &s.path)).take(FOUND).map(|s| json!({"sound": s.path, "name": s.name})).collect();
    let found = json!({"people": bodies(&bench.found.people), "props": bodies(&bench.found.props), "sounds": sounds, "levels": bench.found.levels, "reading": bench.found.reading});
    let desk = bench.desk.as_ref();
    let film = desk.map(|d| {
        let mut film = d.film().clone();
        // Its samples are the person's own voice, and large.
        for own in &mut film.recordings {
            own.samples = std::sync::Arc::from([]);
        }
        serde_json::to_value(film)
    });
    let film = film.transpose().map_err(|why| err(code::REFUSED, why.to_string()))?;
    let shots: Vec<Value> = desk.map(|d| laid(d.film()).into_iter().map(|s| json!({"shot": s.id, "name": s.name, "from": s.from, "to": s.to})).collect()).unwrap_or_default();
    Ok(json!({
        "film": film,
        "file": bench.file,
        "unsaved": bench.unsaved(),
        "draft": desk.is_none().then_some(&bench.draft),
        "start_off": start_off,
        "part": desk.map(|d| d.part),
        "see": desk.map(|d| d.see),
        "head": desk.map(|d| d.head),
        "playing": desk.is_some_and(|d| d.playing),
        "picked": desk.and_then(|d| d.picked()),
        "shots": shots,
        "files": files,
        "found": found,
        "recording": bench.recorder.as_ref().map(|r| json!({"line": r.line, "seconds": r.seconds()})),
        "voices": voices,
        "make": bench.make,
        "video": video(app),
        "videos": bench.videos.finished().iter().map(|v| json!({"path": v.path, "bytes": v.bytes, "frames": v.frames})).collect::<Vec<_>>(),
        "said": bench.said.as_ref().map(|s| match s { Ok(s) | Err(s) => s }),
    }))
}

fn does(app: &mut App, params: &Value) -> Reply {
    let named = params.get("do").and_then(Value::as_str).unwrap_or_default();
    let bad = |why: serde_json::Error| err(code::INVALID_PARAMS, why.to_string());
    let did = if Edit::NAMES.contains(&named) {
        let edit: Edit = serde_json::from_value(params.clone()).map_err(bad)?;
        app.film_edit(&edit, None)
    } else if ACTS.contains(&named) {
        let act: Act = serde_json::from_value(params.clone()).map_err(bad)?;
        if matches!(act, Act::Record { .. }) {
            return Err(err(code::REFUSED, BY_HAND));
        }
        // What starts or opens a film is seen on its page.
        if matches!(act, Act::Start {} | Act::Open { .. } | Act::New {}) {
            app.film_show();
        }
        app.film_act(&act)
    } else {
        return Err(err(code::INVALID_PARAMS, format!("{named:?} is nothing a short film does. session.methods lists what film.do takes")));
    };
    let did = did.map_err(|why| err(code::REFUSED, why))?;
    Ok(json!({"did": did, "picked": app.film.desk.as_ref().and_then(|d| d.picked())}))
}

fn render(app: &mut App, params: &Value) -> Reply {
    if let Some(set) = params.get("set").filter(|s| !s.is_null()) {
        let set = serde_json::from_value(set.clone()).map_err(|why| err(code::INVALID_PARAMS, why.to_string()))?;
        app.film_act(&Act::Make { set }).map_err(|why| err(code::INVALID_PARAMS, why))?;
    }
    let did = app.film_act(&Act::Render {}).map_err(|why| err(code::REFUSED, why))?;
    Ok(json!({"did": did, "video": video(app)}))
}

/// The provider: what it works on is the app's.
pub struct ShortFilm;

impl Provider for ShortFilm {
    fn methods(&self) -> Vec<MethodDef> {
        vec![STATE, DO, RENDER]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        Some(match method {
            m::FILM_STATE => state(app, params),
            m::FILM_DO => does(app, params),
            m::FILM_RENDER => render(app, params),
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
    fn a_call_never_turns_the_microphone_on() {
        let temp = Temp::new("film-api");
        let mut app = crate::app::film::tests::started(&temp.0);
        let line = app.film.desk.as_ref().unwrap().film().lines[0].id;
        let refused = Api::new().call(&mut app, m::FILM_DO, json!({"do": "record", "line": line})).unwrap_err();
        assert_eq!((refused.code, app.film.recorder.is_none()), (code::REFUSED, true));
    }

    #[test]
    fn what_is_done_is_what_is_seen() {
        let temp = Temp::new("film-api-do");
        let mut app = crate::app::film::tests::started(&temp.0);
        let mut api = Api::new();
        let seen = api.call(&mut app, m::FILM_STATE, json!({})).unwrap();
        assert_eq!((&seen["file"], &seen["part"], &seen["unsaved"]), (&json!("soda"), &json!("stage"), &json!(false)));
        let line = seen["film"]["lines"][0]["id"].clone();
        api.call(&mut app, m::FILM_DO, json!({"do": "line", "id": line, "set": {"text": "That thing just ate my dollar."}})).unwrap();
        let seen = api.call(&mut app, m::FILM_STATE, json!({})).unwrap();
        assert_eq!((&seen["film"]["lines"][0]["text"], &seen["unsaved"]), (&json!("That thing just ate my dollar."), &json!(true)));
        assert_eq!(api.call(&mut app, m::FILM_DO, json!({"do": "fly"})).unwrap_err().code, code::INVALID_PARAMS);
        assert_eq!(api.call(&mut app, m::FILM_DO, json!({"do": "go", "to": 1})).unwrap_err().code, code::INVALID_PARAMS);
        // No window, so no device to draw a video with.
        assert_eq!(api.call(&mut app, m::FILM_RENDER, json!({"set": {"best": false}})).unwrap_err().code, code::REFUSED);
        assert_eq!(api.call(&mut app, m::FILM_STATE, json!({})).unwrap()["make"]["best"], false);
    }

    #[test]
    fn with_no_window_a_film_that_plays_goes_on() {
        let temp = Temp::new("film-api-serve");
        let mut app = crate::app::film::tests::started(&temp.0);
        app.film_show();
        app.film_act(&Act::Play { on: Some(true) }).unwrap();
        let (_ask, asked) = std::sync::mpsc::channel();
        let (mut api, mut play) = (Api::new(), crate::play::Play::new());
        for _ in 0..3 {
            assert!(api.serve_once(&mut app, &mut play, &asked, std::time::Duration::from_millis(5)));
        }
        let desk = app.film.desk.as_ref().unwrap();
        assert!(desk.playing && desk.head > 0.0, "the playhead is at {}", desk.head);
    }
}
