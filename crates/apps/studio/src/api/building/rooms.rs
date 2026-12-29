//! The part of `building.*` that builds from single pieces
//! (docs/apps/studio/building-tool.md, "From single pieces"). The World's
//! Building tool makes the same calls (`app::building::rooms`).

use agent_proto::RpcError;
use building_kit::{Grade, Role};
use building_rooms::doc::{Light, Sides};
use building_rooms::{EdgeKey, State};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::super::{MethodDef, P, Reply, def, err};
use super::{GLANCE, STATE, WAIT, invalid, number, picture, rpc, settled, state, with};
use crate::App;
use crate::app::building::rooms::{Change, InRooms, Picked};

/// Pieces one answer lists when it is not said.
const LISTED: usize = 24;

const PIECES: &str = r#"{"edge":"string|null","tried":"[done,of]|null","why_none":"string|null","count":"number","pieces":"[{piece,name,role,fits,covers,ways,picture}]","in_hand":"{piece,way,name,fits}|null"}"#;

pub(super) fn methods() -> Vec<MethodDef> {
    vec![
        def(
            m::BUILDING_BEGIN,
            "Begins a building of single pieces of `style` (a key of building.styles, default the one chosen last), with one empty room, `room_1`. The pieces are read off the disc a level at a time: the building is in hand as soon as the first level is there, and `hand.levels` says how many of how many are read. What fits grows as more arrive. One undo step. REFUSED while other work runs; NO_DOCUMENT with no Halo 2 disc at hand",
            r#"{"style?":"string"}"#,
            STATE,
            "{}",
        ),
        def(
            m::BUILDING_PICK,
            "Picks one of `room`, `edge`, `piece` and `outside` of the building in hand, as a press in the tree or on the picture does; none of them picks nothing. For an open edge, and for a room with no piece in it, it is looked for what fits there: `building.pieces` lists it",
            r#"{"room?":"number","edge?":"string (hand.edges[].edge)","piece?":"number","outside?":"boolean"}"#,
            STATE,
            r#"{"room":1}"#,
        ),
        def(
            m::BUILDING_PIECES,
            "The pieces that fit the picked edge, or begin the picked room, best first. `fits` is exact, close or needs_trim, or null for a piece that begins a room; `covers` is how much of the edge it closes, and `ways` in how many ways it goes there. `role` lists one kind only. `piece` takes one of them in hand, with `way` the one of its ways; `next` takes the one so many on, and `turn` turns the one in hand so many ways. Only pieces whose edge really meets the open one are listed",
            r#"{"piece?":"number (pieces[].piece)","way?":"number (default 0)","next?":"number","turn?":"number","role?":"string","count?":"number (default 24)"}"#,
            PIECES,
            r#"{"next":1}"#,
        ),
        def(
            m::BUILDING_KEEP,
            "Puts the piece in hand where it is shown, and its twin on the other side with `sides` mirrored, then picks the next open edge of the room. `kept` has the numbers of what was put. One undo step. REFUSED when no piece is in hand, or when it would run through another",
            "{}",
            r#"{"kept":"[number]","state":"as building.get"}"#,
            "{}",
        ),
        def(
            m::BUILDING_REMOVE,
            "Takes a piece out of the building in hand, with its twin. One undo step",
            r#"{"piece":"number"}"#,
            STATE,
            r#"{"piece":3}"#,
        ),
        def(
            m::BUILDING_CHANGE,
            "Changes one thing of the building in hand: `floors`, `floor_height`, `sides` (apart or mirrored, of pieces put from then on), `broken` (0 to 1, the share of broken pieces filling takes), `seed`, `add_room` on a floor, `remove_room`, or of `room` its `name`, `size`, `ground` (the material its floors are built in, one of `hand.floor_materials`, or empty for their own), `ways_in` (the doorways filling gives it) or `light` (openings, roof_gap or sky). A size made smaller takes out filled pieces that are past it. One undo step",
            r#"{"floors?":"number","floor_height?":"number","sides?":"string","broken?":"number","seed?":"number","add_room?":"number (a floor, from 0)","remove_room?":"number","room?":"number","name?":"string","size?":"[x,y,z]","ground?":"string","ways_in?":"number","light?":"string"}"#,
            STATE,
            r#"{"add_room":0}"#,
        ),
        def(
            m::BUILDING_FILL,
            "Closes the open edges with pieces that fit, by the building's seed, going on from what a person put. It runs in the background: `working` says how far it is. With `more`, 12 other buildings with the seeds that follow are made instead, and `hand.more` lists them; `open` takes one of those in hand. `stop` ends what runs. Filling is one undo step, and an edge that nothing fits stays open",
            r#"{"more?":"boolean","open?":"number (hand.more[].more)","stop?":"boolean"}"#,
            STATE,
            "{}",
        ),
    ]
}

pub(super) fn call(app: &mut App, method: &str, p: &P) -> Option<Reply> {
    match method {
        m::BUILDING_BEGIN => Some(begin(app, p)),
        m::BUILDING_PICK => Some(pick(app, p)),
        m::BUILDING_PIECES => Some(pieces(app, p)),
        m::BUILDING_KEEP => Some(keep(app)),
        m::BUILDING_REMOVE => Some(remove(app, p)),
        m::BUILDING_CHANGE => Some(change(app, p)),
        m::BUILDING_FILL => Some(fill(app, p)),
        _ => None,
    }
}

fn begin(app: &mut App, p: &P) -> Reply {
    app.rooms_begin(p.opt_str("style")?).map_err(rpc)?;
    settled(app, WAIT)
}

fn picked(p: &P) -> Result<Option<Picked>, RpcError> {
    let edge = p.opt_str("edge")?.map(|key| key.parse::<EdgeKey>().map_err(|e| invalid(format!("edge: {e}")))).transpose()?;
    let all = [
        number(p, "room")?.map(Picked::Room),
        edge.map(Picked::Edge),
        number(p, "piece")?.map(Picked::Piece),
        p.bool("outside")?.then_some(Picked::Outside),
    ];
    let mut all = all.into_iter().flatten();
    let first = all.next();
    if all.next().is_some() {
        return Err(invalid("give one of room, edge, piece and outside"));
    }
    Ok(first)
}

fn pick(app: &mut App, p: &P) -> Reply {
    app.rooms_pick(picked(p)?).map_err(rpc)?;
    settled(app, GLANCE)
}

/// A number that may be below 0.
fn steps(p: &P, k: &str) -> Result<i32, RpcError> {
    i32::try_from(p.i64(k)?).map_err(|_| invalid(format!("{k}: too large")))
}

fn pieces(app: &mut App, p: &P) -> Reply {
    app.wait_rooms(GLANCE);
    let hand = app.building.rooms().cloned();
    let hand = hand.ok_or_else(|| err(code::REFUSED, "no building of single pieces is in hand: begin one with building.begin"))?;
    let given = [p.has("piece"), p.has("next"), p.has("turn")];
    if given.into_iter().filter(|has| *has).count() > 1 {
        return Err(invalid("give one of piece, next and turn"));
    }
    if let Some(kind) = p.opt_usize("piece")? {
        app.rooms_choose(kind, p.opt_usize("way")?.unwrap_or(0)).map_err(rpc)?;
    } else if p.has("next") {
        app.rooms_next(steps(p, "next")?);
    } else if p.has("turn") {
        app.building.rooms.turn(steps(p, "turn")?);
    }
    let role: Option<Role> = word(p, "role")?;
    let count = p.opt_usize("count")?.unwrap_or(LISTED);
    let kinds: Vec<usize> = {
        let all = app.building.rooms.offers().iter().filter(|o| role.is_none_or(|r| o.role == r));
        all.map(|o| o.kind).collect()
    };
    let mut list = Vec::new();
    for kind in kinds.iter().take(count) {
        let shown = app.rooms_card(*kind);
        let rooms = &app.building.rooms;
        let Some(offer) = rooms.offers().iter().find(|o| o.kind == *kind) else { continue };
        let best = offer.ways.first();
        list.push(json!({
            "piece": kind,
            "name": hand.pieces.names.of(*kind),
            "role": offer.role,
            "fits": best.and_then(|w| fits(w.grade)),
            "covers": best.map(|w| w.covers),
            "ways": offer.ways.len(),
            "picture": picture(shown.as_deref())?,
        }));
    }
    let rooms = &app.building.rooms;
    let edge = match rooms.picked() {
        Some(Picked::Edge(key)) => Some(key.to_string()),
        _ => None,
    };
    Ok(json!({
        "edge": edge,
        "tried": rooms.tried(),
        "why_none": rooms.why_none(),
        "count": kinds.len(),
        "pieces": list,
        "in_hand": in_hand(app, &hand),
    }))
}

fn in_hand(app: &App, hand: &InRooms) -> Value {
    let rooms = &app.building.rooms;
    let Some((piece, way)) = rooms.piece().zip(rooms.way()) else { return Value::Null };
    json!({"piece": piece.kind, "way": piece.way, "name": hand.pieces.names.of(piece.kind), "fits": fits(way.grade)})
}

/// How well a piece fits, in the words its file has.
fn fits(grade: Option<Grade>) -> Option<&'static str> {
    Some(match grade? {
        Grade::Exact => "exact",
        Grade::Close => "close",
        Grade::NeedsTrim => "needs_trim",
    })
}

fn keep(app: &mut App) -> Reply {
    let kept = app.rooms_keep().map_err(rpc)?;
    app.wait_rooms(GLANCE);
    Ok(json!({"kept": kept, "state": state(app)?}))
}

fn remove(app: &mut App, p: &P) -> Reply {
    let piece = number(p, "piece")?.ok_or_else(|| invalid("piece is required"))?;
    app.rooms_take_away(piece).map_err(rpc)?;
    state(app)
}

/// One of an enum's words.
fn word<T: DeserializeOwned>(p: &P, k: &str) -> Result<Option<T>, RpcError> {
    let Some(name) = p.opt_str(k)? else { return Ok(None) };
    let found = serde_json::from_value(Value::String(name.into()));
    found.map(Some).map_err(|_| invalid(format!("{k}: {name:?} is none of its words")))
}

fn change(app: &mut App, p: &P) -> Reply {
    let mut all = Vec::new();
    all.extend(p.opt_usize("floors")?.map(Change::Floors));
    all.extend(p.opt_f32("floor_height")?.map(Change::FloorHeight));
    all.extend(word::<Sides>(p, "sides")?.map(Change::Sides));
    all.extend(p.opt_f32("broken")?.map(Change::Broken));
    all.extend(p.opt_u64("seed")?.map(Change::Seed));
    all.extend(p.opt_usize("add_room")?.map(Change::AddRoom));
    all.extend(number(p, "remove_room")?.map(Change::RemoveRoom));
    let of_room = ["name", "size", "ground", "ways_in", "light"].iter().any(|k| p.has(k));
    if of_room {
        let room = number(p, "room")?.ok_or_else(|| invalid("room is required for name, size, ground, ways_in and light"))?;
        all.extend(p.opt_str("name")?.map(|name| Change::RenameRoom(room, name.into())));
        all.extend(p.opt_vec3("size")?.map(|size| Change::Size(room, size)));
        // Null is as good as not given, so an empty word takes it back.
        let ground = p.opt_str("ground")?;
        all.extend(ground.map(|name| Change::Ground(room, (!name.is_empty()).then(|| name.to_owned()))));
        all.extend(number(p, "ways_in")?.map(|count| Change::WaysIn(room, count)));
        all.extend(word::<Light>(p, "light")?.map(|light| Change::Light(room, light)));
    }
    let [one] = <[Change; 1]>::try_from(all).map_err(|_| invalid("give one thing to change"))?;
    app.rooms_change(one).map_err(rpc)?;
    settled(app, GLANCE)
}

fn fill(app: &mut App, p: &P) -> Reply {
    let (more, stop, open) = (p.bool("more")?, p.bool("stop")?, p.opt_usize("open")?);
    if usize::from(more) + usize::from(stop) + usize::from(open.is_some()) > 1 {
        return Err(invalid("give one of more, open and stop"));
    }
    if stop {
        app.rooms_stop();
    } else if let Some(at) = open {
        app.rooms_open_more(at).map_err(rpc)?;
    } else if more {
        app.rooms_more().map_err(rpc)?;
    } else {
        app.rooms_fill().map_err(rpc)?;
    }
    settled(app, WAIT)
}

/// `building.checks` of a building of single pieces.
pub(super) fn checks(hand: &InRooms) -> Value {
    let one = |c: &building_rooms::Check| json!({"name": c.key, "ok": c.state != State::Bad, "warning": c.state == State::Warning, "says": c.says});
    json!({"ok": hand.wrong().is_none(), "checks": hand.checks.iter().map(one).collect::<Vec<_>>()})
}

/// The building of single pieces in hand, as `building.get` tells it.
pub(super) fn told(app: &App, hand: &InRooms) -> Reply {
    let (tool, b) = (&app.building, &hand.building);
    let room = |r: &building_rooms::Room| {
        json!({
            "id": r.id, "name": r.name, "floor": r.floor, "middle": r.middle, "size": r.size, "ground": r.ground,
            "ways_in": r.ways_in, "light": r.light, "pieces": b.count(Some(r.id)),
        })
    };
    let edge = |e: &building_rooms::OpenEdge| {
        json!({
            "edge": e.key.to_string(), "name": e.name, "room": e.room, "side": e.side.name(), "length": e.length,
            "at": hand.frame.point(e.middle),
        })
    };
    let picked = match tool.rooms.picked() {
        None => Value::Null,
        Some(Picked::Room(id)) => json!({"room": id}),
        Some(Picked::Edge(key)) => json!({"edge": key.to_string()}),
        Some(Picked::Piece(id)) => json!({"piece": id}),
        Some(Picked::Outside) => json!({"outside": true}),
    };
    let mut more = Vec::new();
    for (n, one) in tool.rooms.more.iter().enumerate() {
        let b = &one.hand.building;
        more.push(json!({
            "more": n, "seed": b.seed, "pieces": b.pieces.len(), "open_edges": one.hand.open.len(),
            "picture": picture(one.picture.as_deref())?,
        }));
    }
    let pieces = |p: &building_rooms::Placed| json!({"id": p.id, "room": p.room, "from": p.module.to_string(), "fits": fits(p.grade), "filled": p.filled});
    let about = json!({
        "made": "pieces",
        "name": tool.name(),
        "style": b.style,
        "from": hand.pieces.library.style.name,
        "levels": tool.rooms.levels(),
        "reading": tool.rooms.is_reading(),
        "triangles": hand.body.mass.skins.len(),
        "stands": tool.stands(),
        "at": tool.ghost().map(|g| g.at),
    });
    let shape = json!({
        "floors": b.floors.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(),
        "floor_height": b.floor_height,
        "sides": b.sides,
        "broken": b.broken,
        "seed": b.seed,
        "rooms": b.rooms.iter().map(room).collect::<Vec<_>>(),
        "edges": hand.open.iter().map(edge).collect::<Vec<_>>(),
        "pieces": b.pieces.iter().map(pieces).collect::<Vec<_>>(),
        "checks": checks(hand)["checks"],
        "floor_materials": hand.floor_materials(),
        "picked": picked,
        "in_hand": in_hand(app, hand),
        "more": more,
    });
    Ok(with(about, shape))
}
