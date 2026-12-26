//! `palettes.*` (docs/apps/studio/level-palettes.md, "In the editor"): what a
//! level can be filled with, by palette, more like one thing, and one
//! person's favourites and last placed (`app::palettes`). `place.scatter`
//! places what these list, by `id`.

use std::sync::Arc;

use level_palettes::{Catalogue, Entry, Filter, Look, Palette, Place, Route, Within, shelf};
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::palettes::Progress;

/// Entries in one answer unless asked, and at most.
const PAGE: usize = 60;
const MOST: usize = 500;
/// How many are like one unless asked.
const ALIKE: usize = 12;

const LIST: MethodDef = def(
    m::PALETTES_LIST,
    "What a level can be filled with, from every map on the owner's disc (docs/apps/studio/level-palettes.md): the entries of a `palette` (rocks, plants, cover, animals, human, covenant, forerunner, flood, vehicles, weapons, lights, game, wreckage, decals; `unsorted` for what nothing speaks for; none for every palette), narrowed by `look` (who made it), a `map` it is in and `text` (words, each in its name, path, kind or materials), a page at a time. `route` says what placing it takes: `here` (the open level holds it), `bring` (place.scatter with `bring: true`), `structure` (a level's own rock, built from the disc by its `recipe`) or `no`, with the `reason`. `palettes` counts every palette under the same `look`, `map` and `text`. The first call reads the disc in the background and keeps what it finds: until that is done `reading` says how far it is, and the lists are empty. REFUSED with no Halo 2 disc to read",
    r#"{"palette?":"string","look?":"string","map?":"string","text?":"string","offset?":"integer","limit?":"integer (default 60, at most 500)"}"#,
    r#"{"total":"integer","offset":"integer","entries":"[{id:string (place.scatter's item.tag),name:string,kind:string,palette:string|null (null: unsorted),look:string|null,extents:[x,y,z]|null,radius:number (across the floor),maps:[string],from:string (the level it was first read from, and how many more),moves:string,collision:boolean,physics:boolean,why:string (what sorted it),route:here|bring|structure|no,reason:string|null,recipe:string|null,favourite:boolean}]","palettes":"[{id,title,count}]","unsorted":"integer","reading":"{done:integer,total:integer (0 until the maps are counted),map:string (the last one read)}|null"}"#,
    r#"{"palette":"rocks","text":"mossy"}"#,
);

const SIMILAR: MethodDef = def(
    m::PALETTES_SIMILAR,
    "More like entry `id`: the things of its palette most like it by materials, name, size and proportions, the most alike first, each with its `score` (to 1) and `why`. REFUSED while the disc is being read",
    r#"{"id":"string","limit?":"integer (default 12, at most 500)"}"#,
    r#"{"of":"a palettes.list entry","entries":"[a palettes.list entry with {score:number, why_alike:string}]"}"#,
    r#"{"id":"tag:scen:objects\\test\\rock"}"#,
);

const FAVOURITE: MethodDef = def(
    m::PALETTES_FAVOURITE,
    "Keep entry `id` as a favourite, or with `on: false` take it away. Favourites are the person's, for every level",
    r#"{"id":"string","on?":"boolean (default true)"}"#,
    r#"{"id":"string","on":"boolean","favourites":"integer"}"#,
    r#"{"id":"tag:scen:objects\\test\\rock"}"#,
);

const SAVED: MethodDef = def(
    m::PALETTES_SAVED,
    "The person's favourites, the newest first, and the last 32 things place.scatter placed, the last first. `missing` names the ids this disc's catalogue does not have. Empty while the disc is being read",
    "{}",
    r#"{"favourites":"[a palettes.list entry]","recent":"[a palettes.list entry]","missing":"[string]","reading":"as palettes.list's"}"#,
    "{}",
);

const READ: MethodDef = def(
    m::PALETTES_READ,
    "Read the disc for the palettes again, in the background: another disc is open, or the catalogue is an older Studio's. The calls answer with the one there is until the new one is kept. Nothing starts while a read is on. REFUSED with no Halo 2 disc to read",
    "{}",
    r#"{"reading":"as palettes.list's"}"#,
    "{}",
);

pub struct PalettesApi;

impl Provider for PalettesApi {
    fn methods(&self) -> Vec<MethodDef> {
        vec![LIST, SIMILAR, FAVOURITE, SAVED, READ]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        match method {
            m::PALETTES_LIST => Some(list(app, &p)),
            m::PALETTES_SIMILAR => Some(similar(app, &p)),
            m::PALETTES_FAVOURITE => Some(favourite(app, &p)),
            m::PALETTES_SAVED => Some(saved(app)),
            m::PALETTES_READ => Some(read(app)),
            _ => None,
        }
    }
}

fn invalid(why: impl Into<String>) -> agent_proto::RpcError {
    err(code::INVALID_PARAMS, why)
}

fn refused(why: impl Into<String>) -> agent_proto::RpcError {
    err(code::REFUSED, why)
}

fn limit(p: &P, default: usize) -> Result<usize, agent_proto::RpcError> {
    match p.opt_usize("limit")? {
        Some(n) if !(1..=MOST).contains(&n) => Err(invalid(format!("limit: 1 to {MOST}"))),
        n => Ok(n.unwrap_or(default)),
    }
}

/// How `e` gets into the open level.
pub(super) fn route<'a>(app: &App, e: &'a Entry) -> Route<'a> {
    e.route(|group, path| app.placing_tag(&format!("{group}:{path}")).is_ok())
}

fn entry_json(app: &App, all: &Catalogue, e: &Entry) -> Value {
    let id = e.id();
    let route = route(app, e);
    let (reason, recipe) = match &route {
        Route::No(why) => (Some(*why), None),
        Route::Structure(r) => (None, Some(r.key.as_str())),
        Route::Here { .. } | Route::Bring { .. } => (None, None),
    };
    let palette = match e.place {
        Place::Palette(palette) => Some(palette.key()),
        _ => None,
    };
    json!({
        "favourite": app.palettes.shelf().is_favourite(&id),
        "id": id,
        "name": e.name,
        "kind": e.kind.name(),
        "palette": palette,
        "look": e.look.map(Look::name),
        "extents": e.extents,
        "radius": e.footprint(),
        "maps": e.maps,
        "from": all.from(e),
        "moves": e.moves.name(),
        "collision": e.collision,
        "physics": e.physics,
        "why": e.why,
        "route": route.key(),
        "reason": reason,
        "recipe": recipe,
    })
}

fn reading_json(at: Option<Progress>) -> Value {
    at.map_or(Value::Null, |at| json!({"done": at.done, "total": at.of, "map": at.map}))
}

/// The catalogue, or why there is nothing to look in yet.
fn catalogue(app: &mut App) -> Result<Arc<Catalogue>, agent_proto::RpcError> {
    let (catalogue, reading) = app.palettes_stand().map_err(refused)?;
    catalogue.ok_or_else(|| refused(reading.unwrap_or_default().said()))
}

fn read(app: &mut App) -> Reply {
    app.palettes_read(true).map_err(refused)?;
    Ok(json!({"reading": reading_json(app.palettes.progress())}))
}

fn list(app: &mut App, p: &P) -> Reply {
    let within = match p.opt_str("palette")? {
        None => Within::Palettes,
        Some("unsorted") => Within::Unsorted,
        Some(key) => Within::One(Palette::of_key(key).ok_or_else(|| {
            let keys: Vec<_> = Palette::ALL.iter().map(|p| p.key()).collect();
            invalid(format!("palette: {} or unsorted, not {key}", keys.join(", ")))
        })?),
    };
    let look = match p.opt_str("look")? {
        None => None,
        Some(name) => Some(Look::of_name(name).ok_or_else(|| {
            invalid(format!("look: {}, not {name}", Look::ALL.map(Look::name).join(", ")))
        })?),
    };
    let filter = Filter {
        within,
        look,
        map: p.opt_str("map")?.map(str::to_owned),
        text: p.opt_str("text")?.unwrap_or_default().to_owned(),
    };
    let (offset, limit) = (p.opt_usize("offset")?.unwrap_or(0), limit(p, PAGE)?);
    let (catalogue, reading) = app.palettes_stand().map_err(refused)?;
    let catalogue = catalogue.unwrap_or_default();
    app.sync_tags();
    let found = catalogue.matching(&filter);
    let count = |within| catalogue.matching(&Filter { within, ..filter.clone() }).len();
    Ok(json!({
        "total": found.len(),
        "offset": offset,
        "entries": found.iter().skip(offset).take(limit).map(|e| entry_json(app, &catalogue, e)).collect::<Vec<_>>(),
        "palettes": Palette::ALL.map(|p| json!({"id": p.key(), "title": p.title(), "count": count(Within::One(p))})),
        "unsorted": count(Within::Unsorted),
        "reading": reading_json(reading),
    }))
}

fn similar(app: &mut App, p: &P) -> Reply {
    let (id, limit) = (p.str("id")?, limit(p, ALIKE)?);
    let catalogue = catalogue(app)?;
    app.sync_tags();
    let unknown = || refused(format!("no {id} in the palettes"));
    let of = catalogue.get(id).ok_or_else(unknown)?;
    let alike = catalogue.similar(id, limit).ok_or_else(unknown)?;
    let rows: Vec<Value> = alike
        .iter()
        .map(|s| {
            let mut v = entry_json(app, &catalogue, s.entry);
            (v["score"], v["why_alike"]) = (json!(s.score), json!(s.why));
            v
        })
        .collect();
    Ok(json!({"of": entry_json(app, &catalogue, of), "entries": rows}))
}

fn favourite(app: &mut App, p: &P) -> Reply {
    let on = p.get("on").is_none() || p.bool("on")?;
    let id = app.palette_favour(p.str("id")?, on).map_err(refused)?;
    Ok(json!({"id": id, "on": on, "favourites": app.palettes.shelf().favourites.len()}))
}

fn saved(app: &mut App) -> Reply {
    let (catalogue, reading) = app.palettes_stand().map_err(refused)?;
    let Some(catalogue) = catalogue else {
        return Ok(json!({"favourites": [], "recent": [], "missing": [], "reading": reading_json(reading)}));
    };
    app.sync_tags();
    let shelf = app.palettes.shelf();
    let rows = |catalogue: &Catalogue, ids: &[String]| {
        let (found, gone) = shelf::look_up(catalogue, ids);
        (found.into_iter().map(|e| entry_json(app, catalogue, e)).collect::<Vec<_>>(), gone)
    };
    let (favourites, mut missing) = rows(&catalogue, &shelf.favourites);
    let (recent, gone) = rows(&catalogue, &shelf.recent);
    missing.extend(gone);
    missing.sort();
    missing.dedup();
    Ok(json!({"favourites": favourites, "recent": recent, "missing": missing, "reading": reading_json(reading)}))
}
