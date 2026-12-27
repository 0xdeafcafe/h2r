//! `other_games.*` (docs/apps/studio/other-games.md): what Halo 1 and
//! Halo 3 have to place on the open level, and taking one of them, its
//! source converted first when it is not yet (`app::other_games`).
//! `place.scatter` and `place.brush` place what these list, by `id`, with
//! `bring: true`.

use h1_store::key::Game;
use ::workspace::edits::key_text;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::other_games::{Kind, Shelf, Stand, State, Thing, Took};

/// Things in one answer unless asked, and at most.
const PAGE: usize = 60;
const MOST: usize = 500;

const LIST: MethodDef = def(
    m::OTHER_GAMES_LIST,
    "What `game` (halo1 or halo3) has to place on the open level (docs/apps/studio/other-games.md), off the owner's own discs: the things of a `kind` (characters, vehicles, weapons, equipment, scenery, crates, machines, controls, creatures, sounds; none for every kind), in a `state`, narrowed by `text` (words, each in its name, path or kind), a page at a time. `state` of a thing: `ready` (converted: place.scatter places its `id` with `bring: true`), `on_disc` (it converts when it is first taken, by other_games.take) or `broken`, with the `reason`. `kinds` counts every kind under the same `text` and `state`. The first call reads in the background: `reading` is true and the lists are empty until it is done. `missing` says why nothing of the game is at hand and what to do. `converting` is the conversion that runs, and `wanted` the thing that is taken when it ends",
    r#"{"game":"halo1|halo3","kind?":"string","state?":"ready|on_disc|broken","text?":"string","offset?":"integer","limit?":"integer (default 60, at most 500)"}"#,
    r#"{"total":"integer","offset":"integer","things":"[{id:string,name:string,kind:string,state:ready|on_disc|broken,reason:string|null,levels:[string] (by stem),here:boolean (the open level holds it)}]","kinds":"[{id,title,count}]","problems":"[string] (levels that did not read)","reading":"boolean","missing":"string|null","converting":"{source:string,done:integer,total:integer,line:string}|null","wanted":"string|null"}"#,
    r#"{"game":"halo1","kind":"vehicles"}"#,
);

const TAKE: MethodDef = def(
    m::OTHER_GAMES_TAKE,
    "Take thing `id` of `game`, as a press on it in the Library does. A ready one is in hand (`in_hand`: Place puts it down); a character is copied into the level's package, for Squads (`brought`); one still on the disc converts its source first (`converting`) and is taken when that ends. The level stores a reference to it, never its geometry. REFUSED with no level open, for one that did not convert, while another source converts, and for a level that is a file of its own",
    r#"{"game":"halo1|halo3","id":"string (other_games.list's)"}"#,
    r#"{"took":"in_hand|brought|converting","said":"string|null"}"#,
    r#"{"game":"halo1","id":"tag:vehi:halo1\\vehicles\\warthog\\warthog"}"#,
);

const PHYSICS: MethodDef = def(
    m::OTHER_GAMES_PHYSICS,
    "Whose physics a vehicle of another game runs on the open level: its own game's (`own`) or Halo 2's (`halo2`), as the Halo 2 vehicle `as` of its type, scaled to its own mass, wheels and points. With no `set` it only answers. The level's package keeps the choice with the take that brings the vehicle: at once when the package has the take, else with the next Save (`said`). A map holds one of each vehicle, so it is the same for every one placed. REFUSED for a thing with one physics: a turret, a Halo 2 or Halo 3 vehicle (they run Halo 2's as they are), one the open map holds itself, and while the game's things are being read (other_games.list says)",
    r#"{"id":"string (other_games.list's)","set?":"own|halo2"}"#,
    r#"{"physics":"own|halo2","as":"string (vehi:path)","said":"string|null"}"#,
    r#"{"id":"tag:vehi:halo1\\vehicles\\warthog\\warthog","set":"halo2"}"#,
);

pub struct OtherGamesApi;

impl Provider for OtherGamesApi {
    fn methods(&self) -> Vec<MethodDef> {
        vec![LIST, TAKE, PHYSICS]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        match method {
            m::OTHER_GAMES_LIST => Some(list(app, &p)),
            m::OTHER_GAMES_TAKE => Some(take(app, &p)),
            m::OTHER_GAMES_PHYSICS => Some(physics(app, &p)),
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

fn game(p: &P) -> Result<Game, agent_proto::RpcError> {
    let name = p.str("game")?;
    Game::ALL.into_iter().find(|g| g.dir() == name).ok_or_else(|| invalid(format!("game: halo1 or halo3, not {name}")))
}

fn thing_json(app: &App, t: &Thing) -> Value {
    let reason = match &t.state {
        State::Broken(why) => Some(why.as_str()),
        State::Ready | State::OnDisc(_) => None,
    };
    json!({
        "id": t.id,
        "name": t.name,
        "kind": t.kind.key(),
        "state": t.state.id(),
        "reason": reason,
        "levels": t.levels,
        "here": app.placing_tag(&t.id).is_ok(),
    })
}

fn list(app: &mut App, p: &P) -> Reply {
    let game = game(p)?;
    let kind = match p.opt_str("kind")? {
        None => None,
        Some(key) => Some(Kind::of_key(key).ok_or_else(|| {
            invalid(format!("kind: {}, not {key}", Kind::ALL.map(Kind::key).join(", ")))
        })?),
    };
    let state = p.opt_str("state")?;
    if let Some(s) = state.filter(|s| !["ready", "on_disc", "broken"].contains(s)) {
        return Err(invalid(format!("state: ready, on_disc or broken, not {s}")));
    }
    let text = p.opt_str("text")?.unwrap_or_default();
    let offset = p.opt_usize("offset")?.unwrap_or(0);
    let limit = match p.opt_usize("limit")? {
        Some(n) if !(1..=MOST).contains(&n) => return Err(invalid(format!("limit: 1 to {MOST}"))),
        n => n.unwrap_or(PAGE),
    };
    let stand = app.other_game(game);
    app.sync_tags();
    let empty = Shelf::default();
    let shelf = match &stand {
        Stand::Here(shelf) => shelf,
        Stand::Reading | Stand::Missing(_) => &empty,
    };
    let fits: Vec<&Thing> = shelf.things.iter().filter(|t| state.is_none_or(|s| t.state.id() == s) && t.fits(text)).collect();
    let count = |k: Kind| fits.iter().filter(|t| t.kind == k).count();
    let found: Vec<&Thing> = fits.iter().copied().filter(|t| kind.is_none_or(|k| t.kind == k)).collect();
    let converting = app.content_progress().filter(|c| c.finished.is_none());
    Ok(json!({
        "total": found.len(),
        "offset": offset,
        "things": found.iter().skip(offset).take(limit).map(|t| thing_json(app, t)).collect::<Vec<_>>(),
        "kinds": Kind::ALL.map(|k| json!({"id": k.key(), "title": k.title(), "count": count(k)})),
        "problems": shelf.problems,
        "reading": matches!(stand, Stand::Reading),
        "missing": match &stand { Stand::Missing(why) => Some(why), _ => None },
        "converting": converting.map(|c| json!({"source": c.source, "done": c.done, "total": c.total, "line": c.line})),
        "wanted": app.other_games.wanted(game),
    }))
}

fn physics(app: &mut App, p: &P) -> Reply {
    let id = p.str("id")?;
    let halo2 = match p.opt_str("set")? {
        None => None,
        Some("own") => Some(false),
        Some("halo2") => Some(true),
        Some(other) => return Err(invalid(format!("set: own or halo2, not {other}"))),
    };
    let none = || refused(format!("{id} has one physics here, and no other to choose"));
    app.physics_of(id).ok_or_else(none)?;
    let said = match halo2 {
        Some(on) => app.set_physics(id, on).map_err(refused)?,
        None => None,
    };
    let now = app.physics_of(id).ok_or_else(none)?;
    Ok(json!({"physics": if now.on { "halo2" } else { "own" }, "as": key_text(&now.halo2), "said": said}))
}

fn take(app: &mut App, p: &P) -> Reply {
    let (game, id) = (game(p)?, p.str("id")?);
    if matches!(app.other_game(game), Stand::Reading) {
        return Err(refused(format!("what {} has is being read: ask again in a little", game.label())));
    }
    let (took, said) = match app.other_take(game, id).map_err(refused)? {
        Took::InHand => ("in_hand", None),
        Took::Brought(said) => ("brought", Some(said)),
        Took::Converting(said) => ("converting", Some(said)),
    };
    Ok(json!({"took": took, "said": said}))
}
