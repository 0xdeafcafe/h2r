//! Extra Sound editor calls.
use serde_json::json;
use studio_proto::method as m;
use sound_edit::generate::Generator;

use super::{App, MethodDef, P, Reply, def, invalid, mine, named, number, of, refused, revision, whose};
use crate::app::mixes::CompareSide;

pub(super) const GENERATE: MethodDef = def(
    m::MIX_GENERATE,
    "Generate a tone, seeded white noise or an exponential sweep into a mono source. frames is at the project's rate. Add the clip at at or the playhead, on track or a new track. One undo step",
    r#"{"mix?":"integer","revision?":"integer","name?":"string","signal":"{kind:tone,hz}|{kind:noise,seed}|{kind:sweep,start_hz,end_hz}","frames":"integer","peak_dbfs?":"number","track?":"integer","at?":"integer"}"#,
    r#"{"mix":"integer","revision":"integer","clip":"integer"}"#,
    r#"{"signal":{"kind":"tone","hz":440},"frames":22050}"#,
);

pub(super) const COMPARE: MethodDef = def(
    m::MIX_COMPARE,
    "Meter before and after the chosen clip, track or finished sound's effect stack. Use from and to, the picked stretch, or all the sound. play auditions either side at matched loudness where both have audible signal. No undo step",
    r#"{"mix?":"integer","on":"{clip|track|finished}","from?":"integer","to?":"integer","play?":"before|after","matched?":"boolean (default true)","band?":"{shape?,hz,gain_db,q?} (audition only)"}"#,
    r#"{"mix":"integer","before":"{lufs,peak_dbfs,gain_db}","after":"{lufs,peak_dbfs,gain_db}","matched":"boolean"}"#,
    r#"{"on":{"finished":true},"play":"before"}"#,
);

pub(super) fn generate(app: &mut App, p: &P) -> Reply {
    let id = mine(app, p)?;
    let spec = p.get("signal").ok_or_else(|| invalid("Choose a signal"))?;
    let generator: Generator = of("signal", spec)?;
    let default = match generator {
        Generator::Tone { .. } => "Tone",
        Generator::Noise { .. } => "White noise",
        Generator::Sweep { .. } => "Sweep",
    };
    let clip = app.mix_generate(
        id,
        p.opt_str("name")?.unwrap_or(default),
        generator,
        p.u64("frames")?,
        number(p, "peak_dbfs")?.unwrap_or(-12.0),
        p.opt_u64("track")?,
        p.opt_u64("at")?,
    ).map_err(refused)?;
    Ok(json!({"mix":id,"revision":revision(app,id),"clip":clip}))
}

pub(super) fn compare(app: &mut App, p: &P) -> Reply {
    let id = named(app, p)?;
    let range = match (p.opt_u64("from")?, p.opt_u64("to")?) {
        (None, None) => None,
        (Some(from), Some(to)) => Some((from, to)),
        _ => return Err(invalid("Give both comparison ends")),
    };
    let side = p.get("play").map(|v| of::<CompareSide>("play", v)).transpose()?;
    let scope = whose(p)?;
    if let Some(band) = p.get("band") {
        if side.is_some() {
            return Err(invalid("Choose an EQ point or a before and after audition"));
        }
        app.mix_hear_band(id, scope, &of("band", band)?, range).map_err(refused)?;
        return Ok(json!({"mix":id,"playing":true}));
    }
    let result = app.mix_compare_with(id, scope, range, side, (!p.has("matched") || p.bool("matched")?)).map_err(refused)?;
    Ok(json!({"mix":id,"before":result.before,"after":result.after,"matched":result.matched}))
}
