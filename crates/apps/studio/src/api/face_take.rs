use studio_proto::code;
use mocap::face::{PoseBinding, Stretch};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::app::App;

const SOURCES: MethodDef = def(
    "face.sources",
    "List local face capture sources without opening the camera or microphone",
    "{}",
    r#"{"cameras":"[{id,name}]","video_file":"boolean","microphone":"string|null"}"#,
    "{}",
);

const STATE: MethodDef = def(
    "face.take.state",
    "Read the local face take's recording, calibration and cleanup state",
    "{}",
    r#"{"phase":"string","why":"string|null","seconds":"number","ticks":"integer","guessed_mouth_ticks":"integer","voice":"boolean","take":"integer|null","takes":"[{id,ticks,guessed_mouth_ticks,voice}]"}"#,
    "{}",
);

const RECORD: MethodDef = def(
    "face.take.record",
    "Start the face capture source armed by a person in Studio. Refused before arming",
    "{}",
    STATE.result,
    "{}",
);

const STOP: MethodDef = def(
    "face.take.stop",
    "Stop the recording and clean the captured face and voice",
    r#"{"discard?":"boolean"}"#,
    STATE.result,
    "{}",
);

const SELECT: MethodDef = def(
    "face.take.select",
    "Select a cleaned take kept in this Studio session",
    r#"{"take":"integer"}"#,
    STATE.result,
    r#"{"take":1}"#,
);

const USE: MethodDef = def(
    "face.take.use",
    "Use the cleaned take in a Lips document as one undo step. Each optional stretch chooses the mouth source in its half-open range of 30 Hz ticks. A binding names frames of the speaker's own facial pose animation",
    r#"{"tag":"snd! tag","range?":"integer","permutation?":"integer","stretches?":"[{from,to,source:face|words|sound|blend,weights?:{face,words,sound}}]","binding?":"[{frame,channel,gain}]"}"#,
    r#"{"ticks":"integer","facial_bytes":"integer","head_ticks":"integer","message":"string"}"#,
    r#"{"tag":"snd!:dialogue\\example","stretches":[{"from":6,"to":14,"source":"sound"}]}"#,
);

const HEAD: MethodDef = def(
    "face.take.head",
    "Add the cleaned head turn to one animation node as a separate rotation track and one undo step",
    r#"{"document":"integer","node":"integer","first?":"integer","model?":"string"}"#,
    r#"{"ticks":"integer"}"#,
    r#"{"document":1,"node":8,"first":0}"#,
);

fn list<T: DeserializeOwned>(p: &P, key: &str) -> Result<Vec<T>, agent_proto::RpcError> {
    p.get(key).map(|value| {
        serde_json::from_value(value.clone()).map_err(|why| err(code::INVALID_PARAMS, format!("{key}: {why}")))
    }).transpose().map(Option::unwrap_or_default)
}

pub struct FaceTake;

impl Provider for FaceTake {
    fn methods(&self) -> Vec<MethodDef> {
        vec![SOURCES, STATE, RECORD, STOP, SELECT, USE, HEAD]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        call(app, method, params)
    }
}

fn call(app: &mut App, method: &str, params: &Value) -> Option<Reply> {
    let mut do_call = || -> Reply {
        let p = P(params);
        let refused = |why: String| err(code::REFUSED, why);
        match method {
            "face.sources" => {
                let cameras = body_camera::face::cameras().into_iter()
                    .map(|camera| json!({"id": camera.id, "name": camera.name}))
                    .collect::<Vec<_>>();
                let supported = body_camera::face::supported();
                return Ok(json!({
                    "cameras": cameras, "video_file": supported,
                    "microphone": supported.then(body_camera::face::microphone).flatten(),
                }));
            }
            "face.take.state" => {}
            "face.take.record" => app.face_take.record().map_err(refused)?,
            "face.take.stop" => {
                let discard = p.has("discard") && p.bool("discard")?;
                if discard { app.face_take.discard_recording() } else { app.face_take.stop() }.map_err(refused)?;
            }
            "face.take.select" => app.face_take.select(p.u64("take")?).map_err(refused)?,
            "face.take.use" => {
                let id = super::tag_fields::resolve(app, &p)?;
                let range = p.opt_usize("range")?;
                let permutation = p.opt_usize("permutation")?;
                let take = (range.is_some() || permutation.is_some())
                    .then(|| (range.unwrap_or(0), permutation.unwrap_or(0)));
                let stretches = list::<Stretch>(&p, "stretches")?;
                let binding = list::<PoseBinding>(&p, "binding")?;
                app.face_take_tick();
                return app.face_take_use(id, take, &stretches, &binding)
                    .map(|used| json!(used)).map_err(refused);
            }
            "face.take.head" => {
                app.face_take_tick();
                let ticks = app.face_take_key_head(
                    p.u64("document")?, p.usize("node")?, p.opt_usize("first")?.unwrap_or(0),
                    p.opt_str("model")?,
                ).map_err(refused)?;
                return Ok(json!({"ticks": ticks}));
            }
            _ => unreachable!("checked against provider methods"),
        }
        app.face_take_tick();
        Ok(json!(app.face_take.state()))
    };
    match method {
        "face.sources" | "face.take.state" | "face.take.record" | "face.take.stop" |
        "face.take.select" | "face.take.use" | "face.take.head" => Some(do_call()),
        _ => None,
    }
}
