use serde_json::{Value, json};
use sound_edit::SoundKind;

use super::{App, MethodDef, P, Reply, def, invalid, m, mine, named, of, refused, revision};

pub(super) const GAME: MethodDef = def(
    m::MIX_GAME,
    "Prepare a mix as a game sound. kinds lists the sound kinds and their reference classes. defaults reads class, distance, rate and format from a sound of this kind in the open level. use_kind applies those settings in one undo step. If the reference format cannot be written, pass an explicit Xbox ADPCM format or choose another reference. declare_kind sets just the kind and its primary class, or clears the kind if omitted, in one undo step. labels sets the label IDs to save in timeline order as consecutive takes starting at the target take. uses lists the disc tags that refer to the target",
    r#"{"mix?":"integer","revision?":"integer","op":"kinds|defaults|use_kind|declare_kind|labels|uses","kind?":"gun|footstep|speech|loop|door|impact|ambience|music|ui","reference?":"string","format?":"{rate,channels}","labels?":"[integer]"}"#,
    r#"{"kinds?":"[{kind,classes}]","defaults?":"{kind,reference,class,distance,pitch_cents,volume_db,rate,encoding,compression,format}","mix?":"integer","revision?":"integer","target?":"object|null","changed?":"boolean","uses?":"[string]"}"#,
    r#"{"op":"defaults","kind":"gun"}"#,
);

pub(super) fn game(app: &mut App, p: &P) -> Reply {
    let op = p.str("op")?;
    match op {
        "kinds" => Ok(json!({
            "kinds": SoundKind::ALL.map(|kind| json!({"kind": kind, "classes": kind.classes()}))
        })),
        "defaults" | "use_kind" => {
            let kind = of("kind", p.get("kind").ok_or_else(|| invalid("Choose a sound kind"))?)?;
            let reference = p.opt_str("reference")?;
            let defaults = app.mix_kind_defaults(kind, reference).map_err(refused)?;
            if op == "defaults" {
                return Ok(json!({"defaults": defaults}));
            }
            let id = mine(app, p)?;
            let format = p.get("format").map(|value| of("format", value)).transpose()?;
            let was = revision(app, id);
            app.mix_use_kind(id, &defaults, format).map_err(refused)?;
            Ok(changed(app, id, was))
        }
        "labels" => {
            let id = mine(app, p)?;
            let was = revision(app, id);
            let labels = of("labels", p.get("labels").ok_or_else(|| invalid("Give the label IDs to save"))?)?;
            app.mix_game_labels(id, labels).map_err(refused)?;
            Ok(changed(app, id, was))
        }
        "declare_kind" => {
            let id = mine(app, p)?;
            let was = revision(app, id);
            let kind = p.get("kind").map(|v| of("kind", v)).transpose()?;
            app.mix_declare_kind(id, kind).map_err(refused)?;
            Ok(changed(app, id, was))
        }
        "uses" => {
            let id = named(app, p)?;
            Ok(json!({"mix": id, "uses": app.mix_game_uses(id).map_err(refused)?}))
        }
        _ => Err(invalid("Choose kinds, defaults, use_kind, declare_kind, labels or uses")),
    }
}

fn changed(app: &App, id: u64, was: u64) -> Value {
    let target = app.mixes.get(id).ok().and_then(|mix| mix.project().target.as_ref());
    let revision = revision(app, id);
    json!({"mix": id, "revision": revision, "target": target, "changed": revision != was})
}
