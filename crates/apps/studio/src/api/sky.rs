//! `sky.*`: the 3D sky's preset library (docs/apps/studio/sky-library.md):
//! every preset, read whole, edited as a draft drawn live on the sky the
//! open level wears, reverted, saved into a local package and copied under
//! a new name. The state and the rules are `app::sky_library`'s; wearing a
//! preset is `env.sky {preset}` (`api::environment`).
use serde_json::Value;
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::sky_library::{self as lib, Refusal};

const LIST: MethodDef = def(
    m::SKY_LIST,
    "Every 3D sky preset Studio can wear (docs/apps/studio/sky-library.md): the shipped content/sky package's and the local `sky-*` packages' under <data>/packages/ (a local preset of a shipped name stands in its place, `overrides`), each as Studio reads it now (its draft when one is held). `query` narrows as the picker's search does (every word in the label, name, about, seed, family, bodies or layers; `own` and `unavailable` are flags); `family` is halo1, halo2, halo3, earth, space or other. Each row: `name`, `family`, `label`, `about`, `bodies` (`kind`, `colour`, `yaw`, `pitch`, `size` as written; null is the survey's or the kind's), `layers`, `far` (count), `maps`, `seed`, `worn` (the open level's sky wears it), `fits` (true, or `{refused}` with why `env.sky {preset}` would refuse it on the open level), `live` (wearing it needs no map load: its art is in the level's sky now), `draft`, `local`, `package`, `overrides`. REFUSED with no content/sky package; INVALID_PARAMS for an unknown family",
    r#"{"query?":"string","family?":"halo1|halo2|halo3|earth|space|other"}"#,
    r#"{"skies":"[{name,family,label,about,bodies,layers,far,maps,seed,worn,fits,live,draft,local,package,overrides}]","worn":"string|null","dir":"string","local_root":"string","problems":"[string]"}"#,
    r#"{"query":"moon"}"#,
);

const GET: MethodDef = def(
    m::SKY_GET,
    "One 3D sky preset whole (docs/apps/studio/sky-library.md), as Studio reads it now (its draft when one is held): `sky` (every key of the preset as JSON), `yaml`, `path` (its source), `draft`, `local`, `package`, `overrides`, `worn` and `ranges` (each body's dials' ranges, as Studio's bars run them). REFUSED for a name the library does not have",
    r#"{"name":"string"}"#,
    r#"{"name":"string","sky":"every SkyPreset key (format, family, label, about, seed, bodies, layers, atmosphere, world, far)","yaml":"string","path":"string","draft":"boolean","local":"boolean","package":"string|null","overrides":"boolean","worn":"boolean","ranges":"[{index,kind,yaw,pitch,size,distance_km,radius_km,tilt,colour}]"}"#,
    r#"{"name":"delta"}"#,
);

const SET: MethodDef = def(
    m::SKY_SET,
    "Edits a 3D sky preset's draft (docs/apps/studio/sky-library.md), held in Studio by name; the file is not written (sky.save writes it). `label`, `about` and `world` set (null takes `about` or `world` out); `atmosphere` and `layers` merge key by key (null takes a key out; the whole table null is its defaults); `body` `{index, yaw?, pitch?, size?, tilt?, radius_km?, distance_km?, colour?, kind?, art?, phase?, place?, any_of_kind?}` merges into that body (null takes a dial out, back to the survey's or the kind's; `art` is replaced whole); then `remove_body` (an index), then `add_body` (a body with its `kind`). The result is checked as the preset's YAML read back (unknown keys, at most 3 bodies and one of each kind, each dial in range) before the draft changes. When the open level's sky wears the preset the draft is put in force at once, by the resolution a pick uses, with the owner's edits kept (`live`: `bodies` placed again or not and `said`; null when not worn). Answers sky.get's answer. REFUSED for a name the library does not have; INVALID_PARAMS for an edit that does not read or check",
    r#"{"name":"string","label?":"string","about?":"string|null","atmosphere?":"{eye?,rayleigh?,mie?,albedo?,scale?}|null","layers?":"{backdrop?,stars?,horizon?,cloud?}|null","world?":"string|null","body?":"{index,yaw?,pitch?,size?,tilt?,radius_km?,distance_km?,colour?,kind?,art?,phase?,place?,any_of_kind?}","add_body?":"{kind,...}","remove_body?":"integer"}"#,
    r#"{"...":"sky.get's answer","live":"{bodies,said}|null"}"#,
    r#"{"name":"delta","body":{"index":1,"size":9.0}}"#,
);

const REVERT: MethodDef = def(
    m::SKY_REVERT,
    "Drops a 3D sky preset's draft (docs/apps/studio/sky-library.md): the file's preset is read again and, when the open level's sky wears it, put in force at once (`live`). A preset with no draft answers `reverted: false`. Answers sky.get's answer. REFUSED for a name the library does not have",
    r#"{"name":"string"}"#,
    r#"{"...":"sky.get's answer","reverted":"boolean","live":"{bodies,said}|null"}"#,
    r#"{"name":"delta"}"#,
);

const SAVE: MethodDef = def(
    m::SKY_SAVE,
    "Writes a 3D sky preset's draft and drops it (docs/apps/studio/sky-library.md). A shipped content/sky preset is never written: its first save copies it into a local package of its own, <data>/packages/sky-<name>/ (`_` as `-`; made by the rules every local package follows), under the same name and maps, its label gaining \" (edited)\"; that copy then stands over the shipped one and later saves write it. A local preset is written in its package. The source's leading comment lines are kept over the YAML. Answers sky.get's answer with `saved_to`. REFUSED with no draft, when the source changed on disk since the draft began, and for a built-in package",
    r#"{"name":"string"}"#,
    r#"{"...":"sky.get's answer","saved_to":"string","live":"{bodies,said}|null"}"#,
    r#"{"name":"delta"}"#,
);

const NEW: MethodDef = def(
    m::SKY_NEW,
    "Copies a 3D sky preset under a new name (docs/apps/studio/sky-library.md): `from` (its draft when one is held), `name` (lower case letters, digits and _), `label`, `maps` (the maps whose own sky it is, as a sky-preset item names them, [game:]map[#slot,...]; the open level when left out, [] for none). The copy is a new local package, <data>/packages/sky-<name>/, with its one item. Create-only: a name the library has, or a package that exists, is refused. A copy named the open level's own (the default `maps`) is that level's own preset from then on, being the later item. Answers sky.get's answer with `written`. REFUSED for an unknown `from` or a taken name, and with no level open and no `maps`; INVALID_PARAMS for a bad name, label or map",
    r#"{"from":"string","name":"string","label":"string","maps?":"[string]"}"#,
    r#"{"...":"sky.get's answer","written":"string","live":"{bodies,said}|null"}"#,
    r#"{"from":"delta","name":"delta_dusk","label":"Delta Halo at dusk","maps":[]}"#,
);

pub struct SkyApi;

impl Provider for SkyApi {
    fn methods(&self) -> Vec<MethodDef> {
        vec![LIST, GET, SET, REVERT, SAVE, NEW]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        match method {
            m::SKY_LIST | m::SKY_GET | m::SKY_SET | m::SKY_REVERT | m::SKY_SAVE | m::SKY_NEW => Some(dispatch(app, method, params)),
            _ => None,
        }
    }
}

fn dispatch(app: &mut App, method: &str, params: &Value) -> Reply {
    let p = P(params);
    match method {
        m::SKY_LIST => lib::list(app, p.opt_str("query")?, p.opt_str("family")?).map_err(rpc),
        m::SKY_GET => lib::get(app, p.str("name")?).map_err(rpc),
        m::SKY_SET => lib::set(app, p.str("name")?, params).map_err(rpc),
        m::SKY_REVERT => lib::revert(app, p.str("name")?).map_err(rpc),
        m::SKY_SAVE => lib::save(app, p.str("name")?).map_err(rpc),
        _ => new(app, &p),
    }
}

fn rpc(r: Refusal) -> agent_proto::RpcError {
    match r {
        Refusal::Invalid(why) => err(code::INVALID_PARAMS, why),
        Refusal::Refused(why) => err(code::REFUSED, why),
        Refusal::Failed(why) => err(code::FAILED, why),
    }
}

fn new(app: &mut App, p: &P) -> Reply {
    let maps = match p.get("maps") {
        None => None,
        Some(v) => Some(
            v.as_array()
                .and_then(|a| a.iter().map(|m| m.as_str().map(str::to_owned)).collect::<Option<Vec<_>>>())
                .ok_or_else(|| err(code::INVALID_PARAMS, "maps is a list of map names"))?,
        ),
    };
    lib::new(app, p.str("from")?, p.str("name")?, p.str("label")?, maps).map_err(rpc)
}
