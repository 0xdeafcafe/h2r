//! Arming is local to the Sound window. A call can choose a device or
//! capture only while that sound is armed.
use sound_edit::take::{CompPart, CompSettings};

use crate::app::mixes::{CompareSide, OFF, TakeOptions};

use super::{App, MethodDef, P, Reply, def, invalid, json, m, mine, named, number, of, refused};

pub(super) const RECORD: MethodDef = def(
    m::MIX_RECORD,
    "Read, start or stop recording, or work on takes. A person arms and chooses the microphone in the window. Inputs refreshes the device list without arming it, and input confirms the current device. Start begins at at (default the playhead); punch uses at and to or the picked stretch. Round starts another take at a punch end. Track defaults to the picked one. Count_in is 0 to 10 seconds; along overrides monitoring for a take. Gain sets digital input gain. Stop keeps the take and cancel drops it. Hear plays one take alone. Pick proposes a full take with the cleanest measured signal. Comp chooses parts by clip id and project frames and can match levels, shift joins to quiet samples, and place the result. Hear_comp auditions the comp without committing it. Clean applies suggested effects or measures alone with apply false. Reset_cleanup removes the suggestions. Compare measures or plays a side in isolation. Comp, clean and reset_cleanup are one undo step each",
    r#"{"mix?":"integer","revision?":"integer","op?":"state|inputs|input|gain|start|punch|stop|cancel|hear|pick|comp|hear_comp|clean|reset_cleanup|compare","input?":"integer|null","gain_db?":"number","at?":"integer","to?":"integer","track?":"integer","count_in?":"number","round?":"boolean","along?":"boolean","parts?":"[{clip,from,to}]","joins_ms?":"number","quiet_joins?":"boolean","match_loudness?":"boolean","discard_unused?":"boolean","clip?":"integer","apply?":"boolean (default true)","side?":"before|after"}"#,
    r#"{"mix":"integer","revision":"integer","on":"boolean","recording":"boolean","seconds":"number","count_in":"number","level_db":"number|null","peak_db":"number|null","too_loud":"boolean","input_late_ms":"number|null","alignment_ms":"number|null","inputs":"[string]","input":"integer|null","along":"boolean","gain_db":"number","clip":"integer|null","last_clip":"integer|null","pick":"object|null","comp":"[integer]|null","cleanup":"object|null","comparison":"object|null","changed":"boolean"}"#,
    r#"{"op":"state"}"#,
);

pub(super) fn record(app: &mut App, p: &P) -> Reply {
    let op = p.opt_str("op")?.unwrap_or("state");
    let id = if op == "state" { named(app, p)? } else { mine(app, p)? };
    let was = app.mixes.get(id).map_err(refused)?.revision;
    let (mut clip, mut comp, mut cleanup, mut pick, mut comparison) = (None, None, None, None, None);
    match op {
        "state" => {}
        "inputs" => app.mix_list_inputs(),
        "gain" => app.mix_set_input_gain_db(number(p, "gain_db")?.ok_or_else(|| invalid("Give a microphone gain in dB"))?).map_err(refused)?,
        "input" => {
            if app.mix_recorder(id).is_none() {
                return Err(refused(OFF));
            }
            let input = p.get("input").ok_or_else(|| invalid("Choose an input or give null for the system input"))?;
            let input = if input.is_null() { None } else { Some(of::<usize>("input", input)?) };
            app.mix_confirm_input(id, input).map_err(refused)?;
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
                round: p.has("round") && p.bool("round")?,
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
        "cancel" => app.mix_take_cancel(id).map_err(refused)?,
        "hear" => app.mix_take_hear(id, p.u64("clip")?).map_err(refused)?,
        "pick" => pick = Some(app.mix_take_pick(id, p.u64("track")?).map_err(refused)?),
        "comp" | "hear_comp" => {
            let parts = p.get("parts").ok_or_else(|| invalid("parts are required"))?;
            let parts: Vec<CompPart> = of("parts", parts)?;
            let place = match (p.opt_u64("track")?, p.opt_u64("at")?) {
                (Some(track), Some(at)) => Some((track, at)),
                (None, None) => None,
                _ => return Err(invalid("Give both the destination track and its starting frame")),
            };
            let settings = CompSettings {
                quiet_joins: p.has("quiet_joins") && p.bool("quiet_joins")?,
                match_loudness: p.has("match_loudness") && p.bool("match_loudness")?,
                discard_unused: p.has("discard_unused") && p.bool("discard_unused")?,
                place, ..CompSettings::default()
            };
            let joins = number(p, "joins_ms")?;
            if op == "hear_comp" {
                app.mix_audition_comp(id, &parts, joins.unwrap_or(3.0), settings).map_err(refused)?;
            } else {
                comp = Some(if settings == CompSettings::default() && joins.is_none() {
                    app.mix_take_comp(id, &parts)
                } else {
                    app.mix_place_comp(id, &parts, joins.unwrap_or(3.0), settings)
                }.map_err(refused)?);
            }
        }
        "clean" => {
            let clip = p.u64("clip")?;
            let apply = !p.has("apply") || p.bool("apply")?;
            cleanup = Some(app.mix_take_clean(id, clip, apply).map_err(refused)?);
        }
        "reset_cleanup" => app.mix_take_reset_cleanup(id, p.u64("clip")?).map_err(refused)?,
        "compare" => {
            let side = p.get("side").map(|value| of::<CompareSide>("side", value)).transpose()?;
            let matched = !p.has("match_loudness") || p.bool("match_loudness")?;
            comparison = Some(app.mix_take_compare(id, p.u64("clip")?, p.opt_u64("at")?, side, matched).map_err(refused)?);
        }
        other => return Err(invalid(format!("Unknown recording command {other:?}"))),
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
        "inputs": names, "input": chosen, "along": along, "gain_db": app.mix_input_gain_db(), "clip": clip,
        "last_clip": r.and_then(|r| r.last_clip()), "pick": pick, "comp": comp, "cleanup": cleanup,
        "comparison": comparison, "changed": mix.revision != was,
    }))
}
