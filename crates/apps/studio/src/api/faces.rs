//! A person's own lips on a line, as the My face page has it: `face.view` and
//! `face.do` go through the same state as a press does (`app::faces`,
//! docs/apps/studio/face-page.md). A call never turns the camera or the
//! microphone on: only a person at the window does.

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, Provider, Reply, def, err};
use crate::App;
use crate::app::faces::{Act, From, PLAYS, TRACKS, View};
use face_desk::{Part, sight};

const VIEW: MethodDef = def(
    m::FACE_VIEW,
    "What the My face page shows of the sound in front: the part of it, the camera or the video, whether the face can be seen now, the takes of the line, what was guessed in the one in front and what it is made of, and what the line would be given. Nothing changes, and no camera or microphone is turned on. Stretches and guesses are in ticks of the take, 30 a second",
    "{}",
    r#"{"line":"string","step":"set_up|record|clean_up|put_in","view":"side|over|you|character","blend":"number (0 is the person, 1 the character)","points":"boolean","mirror":"boolean","text":"boolean","cameras":"[{id,name}]|null (not looked for yet)","microphone":"string|null","from":"string|null (the camera or the video)","looking":"boolean (it is on)","state":"idle|waiting|counting|recording","seconds":"number (recorded so far)","frames":"integer (recorded so far)","hush":"boolean (it stops when the person stops talking)","sees":"{lips_and_jaw,brows,eyes}|null (no face is in view)","takes":"[{take,seconds,note,best,pictures:boolean}]","take":"integer|null (in front)","head":"number (seconds)","ticks":"integer|null","reading":"boolean (the take is being read: ask again)","guesses":"[{from,to,why,right:boolean}]","settings":"{stretches:[{from,to,source,weights}],right,smooth,mouth,brows,shut,blinks,lead}|null","words":"[{text,from,to}]","said":"string (what the person says)","voice":"yours|line","only_open":"boolean","binding":"[{frame,channel,gain}]","plays":"[{what,by,proven:boolean}]","tracks":"string","put":"boolean (the line has a take of this session)","off":"string|null (why the take cannot go into the line)","last":"string|null"}"#,
    "{}",
);

const DO: MethodDef = def(
    m::FACE_DO,
    "Do what a press on the My face page does, to the sound in front. `do` is step {step}; cameras (look for them again); camera {id}; look {on:false} (turn it off); video {file} (makes a take of an MP4 or a MOV); record, stop, discard; hush {on}; take {take}; best {take}; remove {take}; from {from,to,source,weights?} (what those ticks come from; a blend has weights {face,words,sound}); slice {at}; right {at} (the guess that starts there is right); words_for_guesses; set {set} (any settings of face.view, by name); words {text}; voice {voice}; only_open {on}; binding {binding} (which control of the face is on which frame, 0 to 23, of the character's facial poses); put (gives the line the take, one step of its sound; Save writes it); play; go {at} (seconds); head {document,node,first?,model?} (the turn of the head onto a node of an animation that is open); view {view}; blend {to}; mirror, points, text {on}. Only a person turns the camera and the microphone on: look {on:true} is refused, and record is too while they are off",
    r#"{"do":"string","step?":"set_up|record|clean_up|put_in","id?":"string","on?":"boolean","file?":"string","take?":"integer","from?":"integer","to?":"integer|number","source?":"face|words|sound|blend","weights?":"object|null","at?":"integer|number","set?":"object","text?":"string","voice?":"yours|line","binding?":"[object]","document?":"integer","node?":"integer","first?":"integer|null","model?":"string|null","view?":"side|over|you|character"}"#,
    r#"{"did":"string"}"#,
    r#"{"do":"view","view":"over"}"#,
);

const BY_HAND: &str = "Only a person turns the camera and the microphone on: press Turn on the camera on the page. A video needs neither";

fn view(app: &mut App) -> Reply {
    let line = app.faces_line().map_err(|why| err(code::REFUSED, why))?;
    let words: Vec<Value> = app.faces_words().iter().map(|w| json!({"text": w.text, "from": w.from, "to": w.to})).collect();
    let said = app.faces_text();
    let off = app.faces_put_off();
    let bench = &app.faces;
    let (seconds, frames) = bench.so_far();
    let sees = bench.live.as_ref().map(|face| {
        let [mouth, brows, eyes] = sight(face).map(|s| s.words());
        json!({"lips_and_jaw": mouth, "brows": brows, "eyes": eyes})
    });
    let doc = bench.doc();
    let edits = doc.map(|d| d.edits.now().clone()).unwrap_or_default();
    let takes: Vec<Value> = bench
        .takes()
        .map(|t| json!({"take": t.id, "seconds": t.length(), "note": t.words(), "best": edits.best == Some(t.id), "pictures": !t.pictures.is_empty()}))
        .collect();
    let taken = bench.taken();
    let settings = bench.settings();
    let guesses: Vec<Value> = taken
        .iter()
        .flat_map(|t| t.guesses.iter())
        .map(|g| json!({"from": g.from, "to": g.to, "why": g.why.words(), "right": settings.is_some_and(|s| s.right.contains(&g.from))}))
        .collect();
    Ok(json!({
        "line": line.path,
        "step": bench.step,
        "view": View::of(bench.two.stand),
        "blend": bench.two.blend,
        "points": bench.points,
        "mirror": bench.mirror,
        "text": bench.text,
        "cameras": bench.cameras.as_ref().map(|all| all.iter().map(|c| json!({"id": c.id, "name": c.name})).collect::<Vec<_>>()),
        "microphone": bench.microphone,
        "from": bench.from.as_ref().map(From::name),
        "looking": bench.looking(),
        "state": bench.state(),
        "seconds": seconds,
        "frames": frames,
        "hush": bench.hush,
        "sees": sees,
        "takes": takes,
        "take": taken.map(|t| t.id),
        "head": bench.head(),
        "ticks": taken.map(|t| t.ticks()),
        "reading": taken.is_some_and(|t| t.heard.is_none()),
        "guesses": guesses,
        "settings": settings,
        "words": words,
        "said": said,
        "voice": edits.voice,
        "only_open": edits.only_open,
        "binding": edits.binding,
        "plays": PLAYS.map(|(what, by, proven)| json!({"what": what, "by": by, "proven": proven})),
        "tracks": TRACKS,
        "put": edits.is_put(),
        "off": off,
        "last": bench.said.as_ref().map(|s| match s { Ok(s) | Err(s) => s }),
    }))
}

fn act(app: &mut App, params: &Value) -> Reply {
    let act: Act = serde_json::from_value(params.clone()).map_err(|e| err(code::INVALID_PARAMS, e.to_string()))?;
    // Another camera is opened at once while one is on, so it is by hand too.
    let opens = match &act {
        Act::Look { on } => *on,
        Act::Record {} => !app.faces.looking(),
        Act::Camera { .. } => app.faces.looking(),
        _ => false,
    };
    if opens {
        return Err(err(code::REFUSED, BY_HAND));
    }
    let did = app.faces_act(&act).map_err(|e| err(code::REFUSED, e))?;
    Ok(json!({"did": did}))
}

/// The provider: what it works on is the app's.
pub struct Faces;

impl Provider for Faces {
    fn methods(&self) -> Vec<MethodDef> {
        vec![VIEW, DO]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        Some(match method {
            m::FACE_VIEW => view(app),
            m::FACE_DO => act(app, params),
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
    fn a_call_never_turns_the_camera_or_the_microphone_on() {
        let temp = Temp::new("face-api");
        let mut app = crate::app::shell_tests::app(&temp.0);
        let mut api = Api::new();
        for ask in [json!({"do": "record"}), json!({"do": "look", "on": true})] {
            let refused = api.call(&mut app, m::FACE_DO, ask).unwrap_err();
            assert_eq!((refused.code, refused.message.as_str()), (code::REFUSED, BY_HAND));
        }
        assert!(!app.faces.looking() && !app.faces.busy());
    }

    #[test]
    fn a_word_it_does_not_know_is_refused() {
        let temp = Temp::new("face-api-word");
        let mut app = crate::app::shell_tests::app(&temp.0);
        let mut api = Api::new();
        assert_eq!(api.call(&mut app, m::FACE_DO, json!({"do": "dance"})).unwrap_err().code, code::INVALID_PARAMS);
        assert_eq!(api.call(&mut app, m::FACE_DO, json!({"do": "stop"})).unwrap_err().code, code::REFUSED, "no sound is in front");
    }

    #[test]
    fn each_part_of_a_face_has_its_name() {
        assert_eq!(Part::ALL.map(Part::words), ["Lips and jaw", "Brows", "Eyes"]);
    }
}
