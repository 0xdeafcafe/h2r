//! `colour.*` (docs/apps/studio/design/colour.md): the sets of colours the
//! colour picker shows, a person's own sets, and many colours of a tag or of
//! the level changed together, with the level's pictures listed. They call
//! what the picker and its panes do (`app::colours`). One colour of a tag is
//! written with `tag.set`, one of the level's sky or water with
//! `level_sky.do` and `level_water.do`.

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use bitmap_edit::Recolour;
use crate::App;
use crate::app::colours::Whose;
use crate::app::colours::pictures::Stage;
use crate::app::colours::together::shift_of;
use crate::fields::colour::parse_hex;
use crate::ui::kit::colour::Colour;
use crate::ui::kit::colour::many::{self, Shift, Shows};
use crate::ui::kit::colour::swatches::{Source, Swatch};

const COLOUR: &str = r#"{hex, strength, name}"#;

const SETS: MethodDef = def(
    m::COLOUR_SETS,
    "Every set of colours the colour picker shows. `source` is recent, tag (the tag in front), level, own (saved in the package that edits go to) or game (read from the disc: UNSC, Covenant, Forerunner, Flood and each level's sky). A colour is what the screen shows, `hex`, and how many times stronger than white it is, `strength`. `game` says how the read of the disc goes, null when there is nothing to say. `from` keeps the sets of one source",
    r#"{"from?":"recent|tag|level|own|game"}"#,
    r#"{"sets":"[{id, name, source, colours:[{hex, strength, name}]}]","game":"string|null"}"#,
    r#"{}"#,
);

const MAKE: MethodDef = def(
    m::COLOUR_MAKE,
    "Make a set of colours in the package that edits go to. Of `colours` (each \"#rrggbb\" or {hex, strength?, name?}), or of a `picture` (a PNG or JPEG: up to 12 colours, the most of it first), or empty. A name that is taken gets a number. INVALID_PARAMS for a colour that does not read, REFUSED for a picture or a package that does not",
    r##"{"name?":"string","colours?":"[string|{hex, strength?, name?}]","picture?":"path"}"##,
    r#"{"set":"{id, name, source, colours}"}"#,
    r##"{"name":"Dusk","colours":["#ff9a50",{"hex":"#304878","strength":2,"name":"Moon"}]}"##,
);

const CHANGE: MethodDef = def(
    m::COLOUR_CHANGE,
    "Change one of the package's own sets of colours. One of `put` (a colour at its end, once), `take` (the colour at that place, from 0), `name` or `remove`. The other sets are not a person's to change. INVALID_PARAMS for none or more than one of them, REFUSED for a set or a colour there is not",
    r##"{"set":"string (an id)","put?":"string|{hex, strength?, name?}","take?":"integer","name?":"string","remove?":"boolean"}"##,
    r#"{"set":"{id, name, source, colours}|null"}"#,
    r##"{"set":"set-1","put":"#203040"}"##,
);

const READ_GAME: MethodDef = def(
    m::COLOUR_READ_GAME,
    "Read the disc for the game's sets of colours, in the background. They are kept in ick's cache, never in a package. Nothing starts while a read is on; colour.sets says how it goes. REFUSED with no Halo 2 disc to read",
    r#"{}"#,
    r#"{"game":"string|null"}"#,
    r#"{}"#,
);

const FOUND: MethodDef = def(
    m::COLOUR_FOUND,
    "Every colour of a tag or of the level, as colour.shift counts them. A tag's are its colour fields and the stops of its colour functions, and an effect's are its particles', trails', lights' and decals' too. The level's are its own sky, fog and water where it has them, the sky tag's where it has not, and its light tags'. `most` is how many times stronger than white a colour can be",
    r#"{"tag?":"string|integer (the level's without it)"}"#,
    r#"{"colours":"[{n, name, group, hex, strength, most}]"}"#,
    r#"{"tag":"weap"}"#,
);

const SHIFT: MethodDef = def(
    m::COLOUR_SHIFT,
    "Shift many colours of a tag or of the level together, as one step of Undo. `hue` is degrees round the wheel; `richness`, `brightness`, `contrast` and `warmth` are -1 to 1: grey to full, a quarter to four times as bright, one level of grey to four times as stark, cooler to warmer. `which` takes some of them by `n` (colour.found); without it, all. `recipe` does the rest that bitmap.recolour does to a picture, after those: `tint` and `gradient`. `strength` is how many times as strong a light becomes that can be stronger than white. How much there is of a colour that lets light through stays. Answers how many there were to shift. REFUSED for a colour there is not and a tag that cannot be written",
    r#"{"tag?":"string|integer (the level's without it)","which?":"[integer]","hue?":"number","richness?":"number","brightness?":"number","contrast?":"number","warmth?":"number","strength?":"number","recipe?":"{tint?,gradient?}"}"#,
    r#"{"shifted":"integer"}"#,
    r#"{"tag":"weap","hue":30,"warmth":0.2}"#,
);

const TOGETHER: MethodDef = def(
    "colour.together",
    "Open the level's Colours and Change many panes and set the comparison view. Optional shift values replace the pending adjustment, with the same units as colour.shift. Keep in Studio commits the preview as one undo step",
    r#"{"shows":"before|now|both","hue?":"number","richness?":"number","brightness?":"number","contrast?":"number","warmth?":"number","strength?":"number","recipe?":"{tint?,gradient?}"}"#,
    r#"{"shows":"before|now|both","changed":"integer","total":"integer"}"#,
    r#"{"shows":"both","brightness":-0.14}"#,
);

const PICTURES: MethodDef = def(
    m::COLOUR_PICTURES,
    "The pictures the open level's ground, rocks, bark, leaves, buildings and props wear, the one that covers most first: `share` is how much of the level it covers, 0 to 1, null for plants that are laid, `on` the materials that have it, `colour` the one there is most light of, `also` the other levels that have it, which keep theirs, `size` its sides, `recipe` what bitmap.recolour keeps of it and `off` why it cannot be recoloured. The level is read in the background the first time: ask again while `stage` is reading",
    r#"{}"#,
    r#"{"stage":"reading|read|failed","why":"string|null","pictures":"[{bitmap, name, kind: ground|rock|bark|leaves|building|prop, share, on, also, size, colour, recipe, off}]"}"#,
    r#"{}"#,
);

fn invalid(why: impl Into<String>) -> agent_proto::RpcError {
    err(code::INVALID_PARAMS, why.into())
}

fn refused(why: String) -> agent_proto::RpcError {
    err(code::REFUSED, why)
}

fn word(source: Source) -> &'static str {
    match source {
        Source::Recent => "recent",
        Source::Tag => "tag",
        Source::Level => "level",
        Source::Own => "own",
        Source::Game => "game",
    }
}

fn shown(c: Colour) -> Value {
    json!({"hex": c.hex().to_lowercase(), "strength": c.strength})
}

fn colour(k: &str, v: &Value) -> Result<Swatch, agent_proto::RpcError> {
    let bad = || invalid(format!("{k}: a colour is \"#rrggbb\" or {COLOUR}, not {v}"));
    let hex = v.as_str().or_else(|| v.get("hex")?.as_str()).ok_or_else(bad)?;
    let [r, g, b, alpha] = parse_hex(hex).ok_or_else(bad)?;
    let strength = match v.get("strength") {
        None => 1.0,
        Some(s) => s.as_f64().map(|s| s as f32).filter(|s| (1.0..=crate::fields::colour::STRONGEST).contains(s)).ok_or_else(|| {
            invalid(format!("{k}: strength is 1 to {}, how many times stronger than white", crate::fields::colour::STRONGEST))
        })?,
    };
    let name = v.get("name").and_then(Value::as_str).unwrap_or_default().to_owned();
    Ok(Swatch { colour: Colour { shown: [r, g, b], strength, alpha }, name })
}

fn sets(app: &mut App, from: Option<Source>) -> Vec<Value> {
    app.colour_sets()
        .iter()
        .filter(|s| from.is_none_or(|f| f == s.source))
        .map(|s| {
            let colours: Vec<Value> = s
                .swatches
                .iter()
                .map(|w| {
                    let mut one = shown(w.colour);
                    one["name"] = json!(w.name);
                    one
                })
                .collect();
            json!({"id": s.key, "name": s.name, "source": word(s.source), "colours": colours})
        })
        .collect()
}

fn own(app: &mut App, id: &str) -> Value {
    sets(app, Some(Source::Own)).into_iter().find(|s| s["id"] == id).unwrap_or(Value::Null)
}

fn list(app: &mut App, p: &P) -> Reply {
    let from = match p.opt_str("from")? {
        None => None,
        Some(w) => Some(Source::ALL.into_iter().find(|s| word(*s) == w).ok_or_else(|| invalid(format!("from: recent, tag, level, own or game, not {w:?}")))?),
    };
    let sets = sets(app, from);
    Ok(json!({"sets": sets, "game": app.game_colours_said()}))
}

fn make(app: &mut App, p: &P) -> Reply {
    let name = p.opt_str("name")?;
    let id = match (p.opt_str("picture")?, p.get("colours")) {
        (Some(_), Some(_)) => return Err(invalid("colours or a picture, not both")),
        (Some(file), None) => {
            let id = app.colours_from_picture(std::path::Path::new(file)).map_err(refused)?;
            if let Some(name) = name {
                app.colours_rename(&id, name).map_err(refused)?;
            }
            id
        }
        (None, colours) => {
            let list = match colours {
                None => &[][..],
                Some(v) => v.as_array().ok_or_else(|| invalid("colours: a list"))?,
            };
            let swatches = list.iter().enumerate().map(|(i, v)| colour(&format!("colours[{i}]"), v)).collect::<Result<Vec<_>, _>>()?;
            app.colours_make(name.unwrap_or("Colours"), &swatches).map_err(refused)?
        }
    };
    Ok(json!({"set": own(app, &id)}))
}

fn change(app: &mut App, p: &P) -> Reply {
    let set = p.str("set")?;
    let remove = p.bool("remove")?;
    let asked = [p.has("put"), p.has("take"), p.has("name"), remove];
    if asked.iter().filter(|a| **a).count() != 1 {
        return Err(invalid("one of put, take, name and remove"));
    }
    if let Some(v) = p.get("put") {
        app.colours_put(set, &colour("put", v)?)
    } else if let Some(n) = p.opt_usize("take")? {
        app.colours_take(set, n)
    } else if let Some(name) = p.opt_str("name")? {
        app.colours_rename(set, name)
    } else {
        app.colours_remove(set)
    }
    .map_err(refused)?;
    Ok(json!({"set": own(app, set)}))
}

fn read_game(app: &mut App, _: &P) -> Reply {
    app.game_colours_read().map_err(refused)?;
    Ok(json!({"game": app.game_colours_said()}))
}

/// The tag the call names, else the open level.
fn whose(app: &mut App, p: &P) -> Result<Whose, agent_proto::RpcError> {
    if p.has("tag") {
        return super::tag_fields::resolve(app, p).map(Whose::Tag);
    }
    super::level_sky::level(app)?;
    Ok(Whose::Level)
}

fn found(app: &mut App, p: &P) -> Reply {
    let whose = whose(app, p)?;
    let (_, found) = app.colours_of(whose);
    let all: Vec<Value> = found
        .iter()
        .enumerate()
        .map(|(n, f)| {
            let mut one = shown(f.colour);
            one["n"] = json!(n);
            one["name"] = json!(f.name);
            one["group"] = json!(f.group);
            one["most"] = json!(f.most);
            one
        })
        .collect();
    Ok(json!({"colours": all}))
}

fn pictures(app: &mut App, _: &P) -> Reply {
    super::level_sky::level(app)?;
    app.pictures_again();
    // What the reader has sent is taken in here too: with no window, no frame does it.
    app.pictures_follow();
    let stage = app.colours.pictures.stage().clone();
    let (word, why) = match &stage {
        Stage::Unread | Stage::Reading => ("reading", None),
        Stage::Read => ("read", None),
        Stage::Failed(why) => ("failed", Some(why.clone())),
    };
    let all = app.colours.pictures.all();
    let tags: Vec<map::TagId> = all.iter().map(|w| w.tag).collect();
    let off = app.recolours_off(&tags);
    let rows = all.iter().zip(off).map(|(w, off)| {
        let [r, g, b] = w.colour;
        json!({
            "bitmap": super::scenario::tag_id(w.tag),
            "name": w.path,
            "kind": w.kind.word(),
            "share": w.share,
            "on": w.on,
            "also": *app.colours.pictures.elsewhere(w.tag),
            "size": w.size,
            "colour": format!("#{r:02x}{g:02x}{b:02x}"),
            "recipe": app.recolour_kept(w.tag),
            "off": off,
        })
    });
    let rows: Vec<Value> = rows.collect();
    Ok(json!({"stage": word, "why": why, "pictures": rows}))
}

fn adjustment(p: &P) -> Result<Shift, agent_proto::RpcError> {
    let part = |k: &str| match p.opt_f32(k)?.unwrap_or(0.0) {
        v if (-1.0..=1.0).contains(&v) => Ok(v),
        v => Err(invalid(format!("{k}: -1 to 1, not {v}"))),
    };
    let hue = p.opt_f32("hue")?.unwrap_or(0.0);
    if !hue.is_finite() {
        return Err(invalid("hue: degrees"));
    }
    let strength = p.opt_f32("strength")?.unwrap_or(1.0);
    if !(0.0..=crate::fields::colour::STRONGEST).contains(&strength) {
        return Err(invalid(format!("strength: 0 to {}, not {strength}", crate::fields::colour::STRONGEST)));
    }
    let laid = match p.get("recipe") {
        None => Shift::default(),
        Some(v) => {
            let how: Recolour = serde_json::from_value(v.clone()).map_err(|e| invalid(format!("recipe: {e}")))?;
            how.check().map_err(|e| invalid(format!("recipe: {e}")))?;
            if (how.hue, how.richness, how.light, how.contrast) != (0.0, 0.0, 0.0, 0.0) {
                return Err(invalid("recipe: tint and gradient. hue, richness, brightness and contrast go beside it"));
            }
            shift_of(&how)
        }
    };
    Ok(Shift { hue, saturation: part("richness")?, brightness: part("brightness")?, contrast: part("contrast")?, warmth: part("warmth")?, strength, ..laid })
}

fn shift(app: &mut App, p: &P) -> Reply {
    let shift = adjustment(p)?;
    let which = match p.get("which") {
        None => None,
        Some(v) => {
            let read = || v.as_array()?.iter().map(|n| Some(n.as_u64()? as usize)).collect::<Option<Vec<usize>>>();
            Some(read().ok_or_else(|| invalid("which: a list of places, from 0"))?)
        }
    };
    let whose = whose(app, p)?;
    let shifted = app.colours_shift(whose, which.as_deref(), &shift).map_err(refused)?;
    if whose == Whose::Level {
        super::level_sky::written(app);
    }
    Ok(json!({"shifted": shifted}))
}

fn together(app: &mut App, p: &P) -> Reply {
    let word = p.str("shows")?;
    let shows = match word {
        "before" => Shows::Before,
        "now" => Shows::Now,
        "both" => Shows::Both,
        _ => return Err(invalid("shows: choose before, now or both")),
    };
    let shift = ["hue", "richness", "brightness", "contrast", "warmth", "strength", "recipe"]
        .iter()
        .any(|key| p.has(key))
        .then(|| adjustment(p))
        .transpose()?;
    if !app.level_colours_open() || many::textures_open() {
        app.colours_many(Source::Level).map_err(refused)?;
    }
    if let Some(shift) = shift {
        many::adjust(shift);
    }
    many::show(shows);
    let [changed, total] = many::count();
    Ok(json!({"shows": word, "changed": changed, "total": total}))
}

#[derive(Default)]
pub struct ColourSets;

impl Provider for ColourSets {
    fn methods(&self) -> Vec<MethodDef> {
        vec![SETS, MAKE, CHANGE, READ_GAME, FOUND, SHIFT, TOGETHER, PICTURES]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let run: fn(&mut App, &P) -> Reply = match method {
            m::COLOUR_SETS => list,
            m::COLOUR_MAKE => make,
            m::COLOUR_CHANGE => change,
            m::COLOUR_READ_GAME => read_game,
            m::COLOUR_FOUND => found,
            m::COLOUR_SHIFT => shift,
            "colour.together" => together,
            m::COLOUR_PICTURES => pictures,
            _ => return None,
        };
        Some(run(app, &P(params)))
    }
}
