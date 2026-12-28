//! Arming is local to the Sound window. A call can choose a device or
//! capture only while that sound is armed.
use sound_edit::take::CompPart;

use crate::app::mixes::{OFF, TakeOptions};

use super::{App, MethodDef, P, Reply, def, invalid, json, m, mine, named, number, of, refused};

pub(super) const RECORD: MethodDef = def(
    m::MIX_RECORD,
    "Read, start or stop recording, or edit recorded takes. Only a person can turn the microphone on in the Sound window. While it is armed and idle, input chooses an input index or null for the system input. Start begins at at (default the playhead); punch uses at and to or the picked stretch, and captures only up to the end of that stretch. Track defaults to the picked one. Count_in is 0 to 10 seconds before keeping the input. Along overrides Play the rest for this take. Stop ends the take or cancels an unfinished count-in. State reads the input choices, meter and capture delay. Comp chooses ranges from takes on the same track, by clip id and project frames. Clean measures a take and adds the suggested effects, or measures alone with apply false. Comp and Clean are one undo step each",
    r#"{"mix?":"integer","revision?":"integer","op?":"state|input|start|punch|stop|comp|clean","input?":"integer|null","at?":"integer","to?":"integer","track?":"integer","count_in?":"number","along?":"boolean","parts?":"[{clip,from,to}]","clip?":"integer","apply?":"boolean (default true)"}"#,
    r#"{"mix":"integer","revision":"integer","on":"boolean","recording":"boolean","seconds":"number","count_in":"number","level_db":"number|null","peak_db":"number|null","too_loud":"boolean","input_late_ms":"number|null","alignment_ms":"number|null","inputs":"[string]","input":"integer|null","along":"boolean","clip":"integer|null","last_clip":"integer|null","comp":"[integer]|null","cleanup":"object|null","changed":"boolean"}"#,
    r#"{"op":"state"}"#,
);

pub(super) fn record(app: &mut App, p: &P) -> Reply {
    let op = p.opt_str("op")?.unwrap_or("state");
    let id = if op == "state" { named(app, p)? } else { mine(app, p)? };
    let was = app.mixes.get(id).map_err(refused)?.revision;
    let (mut clip, mut comp, mut cleanup) = (None, None, None);
    match op {
        "state" => {}
        "input" => {
            if app.mix_recorder(id).is_none() {
                return Err(refused(OFF));
            }
            let input = p.get("input").ok_or_else(|| invalid("Choose an input or give null for the system input"))?;
            let input = if input.is_null() { None } else { Some(of::<usize>("input", input)?) };
            app.mix_armed_input(id, input).map_err(refused)?;
        }
        "start" | "punch" => {
            if app.mix_recorder(id).is_none() {
                return Err(refused(OFF));
            }
            let mut at = p.opt_u64("at")?;
            let mut to = p.opt_u64("to")?;
            let mut track = p.opt_u64("track")?;
            if op == "punch" {
                match (at, to) {
                    (None, None) => {
                        let mix = app.mixes.get(id).map_err(refused)?;
                        let chosen = mix.stretch.as_ref().ok_or_else(|| refused("pick a stretch to punch in over"))?;
                        (at, to) = (Some(chosen.from), Some(chosen.to));
                        if let [only] = chosen.tracks.as_slice() {
                            track = track.or(Some(*only));
                        }
                    }
                    (Some(_), Some(_)) => {}
                    _ => return Err(invalid("give both at and to, or use the picked stretch")),
                }
            }
            let options = TakeOptions {
                count_in: number(p, "count_in")?.unwrap_or_default(),
                to,
                along: p.has("along").then(|| p.bool("along")).transpose()?,
            };
            app.mix_take_begin_with(id, at, track, options).map_err(refused)?;
        }
        "stop" => {
            let taking = app.mix_recorder(id).ok_or_else(|| refused(OFF))?.is_taking();
            if !taking {
                return Err(refused("no take is being recorded"));
            }
            clip = app.mix_take_end().map_err(refused)?;
        }
        "comp" => {
            let parts = p.get("parts").ok_or_else(|| invalid("parts are required"))?;
            let parts: Vec<CompPart> = of("parts", parts)?;
            comp = Some(app.mix_take_comp(id, &parts).map_err(refused)?);
        }
        "clean" => {
            let clip = p.u64("clip")?;
            let apply = !p.has("apply") || p.bool("apply")?;
            cleanup = Some(app.mix_take_clean(id, clip, apply).map_err(refused)?);
        }
        other => return Err(invalid(format!("op: {other:?} is not state, input, start, punch, stop, comp or clean"))),
    }
    let mix = app.mixes.get(id).map_err(refused)?;
    let r = app.mix_recorder(id);
    let count = r.map_or(0.0, |r| r.count_in());
    let (inputs, chosen, along) = app.mix_inputs();
    let names: Vec<_> = inputs.iter().map(|input| &input.name).collect();
    let db = |level: Option<f32>| level.filter(|l| *l > 0.0).map(|l| 20.0 * f64::from(l).log10());
    Ok(json!({
        "mix": id, "revision": mix.revision, "on": r.is_some(),
        "recording": count == 0.0 && r.is_some_and(|r| r.is_taking()), "seconds": r.map_or(0.0, |r| r.seconds()), "count_in": count,
        "level_db": db(r.map(|r| r.level())), "peak_db": db(r.map(|r| r.loudest())), "too_loud": r.is_some_and(|r| r.too_loud()),
        "input_late_ms": r.and_then(|r| r.input_late_ms()), "alignment_ms": r.and_then(|r| r.alignment_ms(mix.rate())),
        "inputs": names, "input": chosen, "along": along, "clip": clip, "last_clip": r.and_then(|r| r.last_clip()),
        "comp": comp, "cleanup": cleanup, "changed": mix.revision != was,
    }))
}
