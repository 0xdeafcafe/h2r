//! `building.*` (docs/apps/studio/building-tool.md, "In Studio"): buildings
//! made of whole structures of the disc, offered, changed in hand and stood
//! in the open map. The Building tool of the World makes the same calls
//! (`app::building`).
//!
//! A call that starts work waits a moment for it. While it goes on the answer
//! has `working`, and `building.get` gives what came of it.

use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use agent_proto::RpcError;
use building_chunks::Wish;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::structure::{built, import_bake, opt_bool, rpc};
use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::building::{Ask, COUNT, InHand, Like, Move, Offered};
use crate::app::map_pack::Picture;

/// How long a call waits for a step, and for one that may read the disc.
const WAIT: Duration = Duration::from_secs(5);
const GLANCE: Duration = Duration::from_millis(250);
/// How long a picture's file is kept.
const PICTURE_KEPT: Duration = Duration::from_secs(24 * 60 * 60);

const STATE: &str = r#"{"style":"string|null","working":"{doing,done,of}|null","problem":"string|null","offer":"{style,seed,tried,cards:[{id,from,size,triangles,doors,windows,did:[string],picture}]}","hand":"{name,style,from,size,triangles,doors,windows,did:[string],handles:[{id,pulls,at,out,notch,adds,drops}],checks:[{name,ok,says}],stands:number|null,pictures:[string]}|null","fits":"{handle,list:[{with,does,size,triangles,picture}]}|null","files":"[string]","can_undo":"boolean","can_redo":"boolean"}"#;

const GOT: &str = r#"{"style":"string|null","working":"{doing,done,of}|null","problem":"string|null","offer":"as building.offer","hand":"as building.offer","fits":"as building.offer","files":"[string]","can_undo":"boolean","can_redo":"boolean","file?":"{name,path,document}"}"#;

/// The `building.*` methods.
pub struct Building;

impl Provider for Building {
    fn methods(&self) -> Vec<MethodDef> {
        vec![
            def(
                m::BUILDING_STYLES,
                "The styles a building can be made in: one for each level of the disc at hand whose structures are known, and those of a few levels built by the same hands first. A building is made of one style's structures only. NO_DOCUMENT with no Halo 2 disc at hand",
                "{}",
                r#"{"styles":"[{key,name,levels:[string]}]"}"#,
                "{}",
            ),
            def(
                m::BUILDING_OFFER,
                "Makes many buildings of `style` (default the one chosen last) from its whole structures and keeps the `count` best, each unlike the others, as cards. It runs in the background and answers at once: `building.get` tells how far it is, then has the cards. A style's structures are read off the disc the first time, about two minutes for a large one, and kept. The same `seed` gives the same buildings. `wish` holds sizes in world units and the least ways in. `like` is a card's id, or `hand` for the building in hand: others that go on from it. `stop` ends the work under way instead. INVALID_PARAMS for a style the disc lacks or a card that is gone; REFUSED while other work runs",
                r#"{"style?":"string (a key of building.styles)","seed?":"number (default 0)","count?":"number (1 to 48, default 12)","wish?":"{long?,wide?,high?,openings?}","like?":"number (a card's id) or hand","stop?":"boolean"}"#,
                STATE,
                r#"{"stop":true}"#,
            ),
            def(
                m::BUILDING_OPEN,
                "Puts a building in hand: `card`, the id of one offered, or `file`, the name of one the open map keeps in `sources/<map>/<name>.building.yaml`. One undo step. INVALID_PARAMS for a card that is not among those offered last; NO_DOCUMENT for a file that is not there",
                r#"{"card?":"number","file?":"string (a name, without .building.yaml)"}"#,
                STATE,
                r#"{"card":1}"#,
            ),
            def(
                m::BUILDING_HANDLES,
                "What of the building in hand can be pulled: its ends (`x-low`, `x-high`, `y-low`, `y-high`, `up`), its wings and its open joints. `pulls` is a bay, a storey, a stretch of plain wall, nothing, or a joint; `notch` is how far one more or one less moves it, in world units; `adds` and `drops` are whether one more or one less can be had now. `at` and `out` are with the building's middle over 0,0 and its front to +x. REFUSED with no building in hand",
                "{}",
                r#"{"handles":"[{id,pulls,at,out,notch,adds,drops}]"}"#,
                "{}",
            ),
            def(
                m::BUILDING_STEP,
                "Changes the building in hand at `handle`: `times` pulls it out by that many bays, storeys or stretches, or in when it is below 0; `with` takes the thing of that number in the last `building.fits`: another structure's end, top or wing, this one's own end mirrored, or what closes a joint. Or `undo` or `redo` takes the last step or placing back, or does it again. One undo step. Nothing changes when it cannot be done, and the answer says why: REFUSED",
                r#"{"handle?":"string","times?":"number (not 0)","with?":"number","undo?":"boolean","redo?":"boolean"}"#,
                STATE,
                r#"{"handle":"x-high","times":1}"#,
            ),
            def(
                m::BUILDING_FITS,
                "What else fits at `handle` of the building in hand, nearest the game's own buildings first, each with a picture of the whole building with it. `building.step {handle, with}` takes one",
                r#"{"handle":"string"}"#,
                STATE,
                r#"{"handle":"x-high"}"#,
            ),
            def(
                m::BUILDING_CHECKS,
                "What is looked at before the building in hand goes in a level, each in a sentence: open edges, its foot on level ground, whether it is one body, walls with no back, its stairs, and its triangles against the 32,767 a level can hold. `ok` is whether all are. REFUSED with no building in hand",
                "{}",
                r#"{"ok":"boolean","checks":"[{name,ok,says}]"}"#,
                "{}",
            ),
            def(
                m::BUILDING_PLACE,
                "Stands the building in hand in the open map, which map.new made and which has no unsaved edits: writes its file, makes the ground sheet level round it and joins the two, builds the map again with it and opens it. `at` is where its middle goes in world units; with two numbers it stands on the ground sheet. `turn` is in degrees from +x towards +y its front faces. `id` is a building that stands there, which this one takes the place of; others of the same file follow. All of it is one undo step (`building.step {undo}`). `ground` is why the ground does not meet it, when it does not. The map is marked as made from the disc, as one with a structure in it is, and `structure.placed` lists it. REFUSED when a check fails, with the sentence",
                r#"{"at":"[x,y] or [x,y,z]","turn?":"number (default 0)","id?":"number","name?":"string","bake?":"boolean (default true)"}"#,
                r#"{"id":"number","file":"string","ground":"string|null","map":"string","dir":"string","map_id":"string","scenario":"string","opened":"boolean","imported":"{materials,problems,...}","bake":"{job} | {skipped: string}","seconds":"number","timings":"[{stage,seconds,count}]"}"#,
                r#"{"at":[0,0],"turn":90}"#,
            ),
            def(
                m::BUILDING_SAVE,
                "Writes the building in hand to `sources/<map>/<name>.building.yaml` of the open package: the structures it is made of by name and what was done to them, never their geometry. `name` is small letters, digits and dashes (default the one it has). REFUSED when another building has the name, unless `replace`",
                r#"{"name?":"string","replace?":"boolean (default false)"}"#,
                r#"{"name":"string","path":"string"}"#,
                "{}",
            ),
            def(
                m::BUILDING_GET,
                "The Building tool as it stands: the style, the work under way, the cards offered last, the building in hand and the open map's building files. With `file`, that file's document as well. The pictures are kept for a day and are marked as made from the disc",
                r#"{"file?":"string (a name, without .building.yaml)"}"#,
                GOT,
                "{}",
            ),
        ]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        match method {
            m::BUILDING_STYLES => Some(styles(app)),
            m::BUILDING_OFFER => Some(offer(app, &p)),
            m::BUILDING_OPEN => Some(open(app, &p)),
            m::BUILDING_HANDLES => Some(in_hand(app).map(|hand| json!({"handles": handles(hand)}))),
            m::BUILDING_STEP => Some(step(app, &p)),
            m::BUILDING_FITS => Some(fits(app, &p)),
            m::BUILDING_CHECKS => {
                Some(in_hand(app).map(|hand| json!({"ok": hand.checks.iter().all(|c| c.ok), "checks": hand.checks})))
            }
            m::BUILDING_PLACE => Some(place(app, &p)),
            m::BUILDING_SAVE => Some(save(app, &p)),
            m::BUILDING_GET => Some(get(app, &p)),
            _ => None,
        }
    }
}

fn invalid(why: impl Into<String>) -> RpcError {
    err(code::INVALID_PARAMS, why)
}

fn in_hand(app: &App) -> Result<&InHand, RpcError> {
    let hand = app.building.hand().map(|h| &**h);
    hand.ok_or_else(|| err(code::REFUSED, "no building is in hand: open a card or a file with building.open"))
}

fn styles(app: &mut App) -> Reply {
    let styles = app.building_styles().map_err(rpc)?;
    let styles: Vec<Value> = styles.iter().map(|s| json!({"key": s.key, "name": s.name, "levels": s.levels})).collect();
    Ok(json!({"styles": styles}))
}

/// Waits for what was started, and gives the tool as it stands then.
fn settled(app: &mut App, long: Duration) -> Reply {
    if app.wait_building(long)
        && let Some(why) = app.building.problem()
    {
        return Err(err(code::REFUSED, why));
    }
    state(app)
}

fn wish(p: &P) -> Result<Wish, RpcError> {
    let Some(v) = p.get("wish") else { return Ok(Wish::default()) };
    if !v.is_object() {
        return Err(invalid("wish: {long?, wide?, high?, openings?}"));
    }
    let p = P(v);
    Ok(Wish { long: p.opt_f32("long")?, wide: p.opt_f32("wide")?, high: p.opt_f32("high")?, openings: p.opt_usize("openings")? })
}

fn number(p: &P, k: &str) -> Result<Option<u32>, RpcError> {
    p.opt_u64(k)?.map(|n| u32::try_from(n).map_err(|_| invalid(format!("{k}: {n} is too large")))).transpose()
}

/// The building others should be like: a card's number, or `hand`.
fn like(p: &P) -> Result<Option<Like>, RpcError> {
    if p.get("like").and_then(Value::as_str) == Some("hand") {
        return Ok(Some(Like::Hand));
    }
    Ok(number(p, "like")?.map(Like::Card))
}

fn offer(app: &mut App, p: &P) -> Reply {
    if p.bool("stop")? {
        app.building_stop();
        app.wait_building(WAIT);
        return state(app);
    }
    let ask = Ask {
        seed: p.opt_u64("seed")?.unwrap_or(0),
        count: p.opt_usize("count")?.unwrap_or(COUNT),
        wish: wish(p)?,
        like: like(p)?,
    };
    forget_pictures();
    app.building_offer(p.opt_str("style")?, ask).map_err(rpc)?;
    settled(app, GLANCE)
}

fn open(app: &mut App, p: &P) -> Reply {
    let started = match (number(p, "card")?, p.opt_str("file")?) {
        (Some(id), None) => app.building_open_card(id),
        (None, Some(name)) => app.building_open_file(name),
        _ => return Err(invalid("give card or file")),
    };
    started.map_err(rpc)?;
    settled(app, WAIT)
}

fn step(app: &mut App, p: &P) -> Reply {
    let (undo, redo) = (p.bool("undo")?, p.bool("redo")?);
    if undo || redo {
        if undo == redo || p.has("handle") {
            return Err(invalid("give undo, redo, or a handle"));
        }
        app.building_undo_redo(undo).map_err(rpc)?;
        // One that took a placing back built the map again.
        if app.new_map_running().is_some() {
            built(app)?;
        }
        return state(app);
    }
    let does = match (p.get("times"), p.opt_usize("with")?) {
        (Some(_), None) => Move::Pull(i32::try_from(p.i64("times")?).map_err(|_| invalid("times: too large"))?),
        (None, Some(n)) => Move::Swap(n),
        _ => return Err(invalid("give times or with")),
    };
    app.building_step(p.str("handle")?, does).map_err(rpc)?;
    settled(app, WAIT)
}

fn fits(app: &mut App, p: &P) -> Reply {
    app.building_fits(p.str("handle")?).map_err(rpc)?;
    settled(app, WAIT)
}

/// `at` as a place on the map, with its height when it was given.
fn place_at(p: &P) -> Result<([f32; 2], Option<f32>), RpcError> {
    let at = p.get("at").ok_or_else(|| invalid("at is required"))?;
    let of = at.as_array().map(|a| a.iter().map(|x| x.as_f64().map(|x| x as f32).filter(|x| x.is_finite())).collect::<Vec<_>>());
    match of.as_deref() {
        Some([Some(x), Some(y)]) => Ok(([*x, *y], None)),
        Some([Some(x), Some(y), Some(z)]) => Ok(([*x, *y], Some(*z))),
        _ => Err(invalid(format!("at: expected [x, y] or [x, y, z], not {at}"))),
    }
}

fn place(app: &mut App, p: &P) -> Reply {
    let (at, z) = place_at(p)?;
    let turn = p.opt_f32("turn")?.unwrap_or(0.0);
    let over = number(p, "id")?;
    let bake = opt_bool(p, "bake")?.unwrap_or(true);
    if let Some(name) = p.opt_str("name")? {
        app.building.rename(name.to_owned());
    }
    let placed = app.building_place(at, z, turn, over).map_err(rpc)?;
    let mut out = built(app)?;
    out["id"] = json!(placed.id);
    out["file"] = json!(placed.file.display().to_string());
    out["ground"] = json!(placed.apart);
    if let Some(w) = app.new_map_written().cloned() {
        out["bake"] = import_bake(app, &w, bake);
    }
    Ok(out)
}

fn save(app: &mut App, p: &P) -> Reply {
    let at = app.building_save(p.opt_str("name")?, p.bool("replace")?).map_err(rpc)?;
    Ok(json!({"name": app.building.name(), "path": at.display().to_string()}))
}

fn get(app: &mut App, p: &P) -> Reply {
    app.wait_building(Duration::ZERO);
    let mut out = state(app)?;
    if let Some(name) = p.opt_str("file")? {
        let (path, form) = app.building_read(name).map_err(rpc)?;
        let document = serde_json::to_value(&form).map_err(|e| err(code::FAILED, e.to_string()))?;
        out["file"] = json!({"name": name, "path": path.display().to_string(), "document": document});
    }
    Ok(out)
}

fn handles(hand: &InHand) -> Vec<Value> {
    let one = |h: &building_chunks::Handle| {
        let (at, out) = hand.grip(h);
        json!({"id": h.id, "pulls": h.pulls, "at": at, "out": out, "notch": h.notch, "adds": h.adds, "drops": h.drops})
    };
    hand.handles.iter().map(one).collect()
}

/// A building's numbers.
fn told(j: &building_chunks::Judged) -> Value {
    json!({"size": j.size, "triangles": j.faces, "doors": j.doors, "windows": j.openings.saturating_sub(j.doors)})
}

fn with(mut to: Value, more: Value) -> Value {
    if let (Some(to), Value::Object(more)) = (to.as_object_mut(), more) {
        to.extend(more);
    }
    to
}

fn card(c: &Offered) -> Result<Value, RpcError> {
    let did: Vec<String> = c.made.steps.iter().map(|s| s.says()).collect();
    let more = json!({"id": c.id, "from": c.base, "did": did, "picture": picture(c.picture.as_deref())?});
    Ok(with(told(&c.made.judged), more))
}

fn state(app: &App) -> Reply {
    let tool = &app.building;
    let cards = tool.offer().cards.iter().map(card).collect::<Result<Vec<_>, _>>()?;
    let hand = match tool.hand() {
        None => Value::Null,
        Some(hand) => {
            let pictures = hand.pictures.iter().map(|p| picture(p.as_deref())).collect::<Result<Vec<_>, _>>()?;
            with(
                told(&hand.held.judged),
                json!({
                    "name": tool.name(),
                    "style": hand.ready.style.key,
                    "from": hand.ready.styled.sources[hand.held.base].key,
                    "did": hand.says(),
                    "handles": handles(hand),
                    "checks": hand.checks,
                    "stands": tool.stands(),
                    "pictures": pictures,
                }),
            )
        }
    };
    let fits = match tool.fitting() {
        None => Value::Null,
        Some(f) => {
            let mut list = Vec::new();
            for (n, (fit, shown)) in f.list.iter().enumerate() {
                let more = json!({"with": n, "does": fit.step.says(), "picture": picture(shown.as_deref())?});
                list.push(with(told(&fit.held.judged), more));
            }
            json!({"handle": f.handle, "list": list})
        }
    };
    let working = tool.progress().map(|at| json!({"doing": at.doing, "done": at.done, "of": at.of}));
    let offer = tool.offer();
    Ok(json!({
        "style": tool.style(),
        "working": working,
        "problem": tool.problem(),
        "offer": {"style": offer.style, "seed": offer.seed, "tried": offer.tried, "cards": cards},
        "hand": hand,
        "fits": fits,
        "files": app.building_files(),
        "can_undo": tool.can_undo(),
        "can_redo": tool.can_redo(),
    }))
}

fn pictures() -> PathBuf {
    agent_proto::cache_dir().join("buildings").join("pictures")
}

/// The file of a picture, sealed as made from the disc. Tests write none.
fn picture(shown: Option<&Picture>) -> Result<Option<String>, RpcError> {
    let Some(shown) = shown.filter(|_| !cfg!(test)) else { return Ok(None) };
    let picture = structure_import::Picture { name: String::new(), width: shown.width, height: shown.height, rgba: shown.rgba.clone() };
    let dir = pictures();
    let file = level_read::looks::keep(&dir, &picture).map_err(|e| err(code::FAILED, format!("a picture was not written: {e:#}")))?;
    Ok(Some(dir.join(file).display().to_string()))
}

/// Lets go of the pictures that were written long ago.
fn forget_pictures() {
    if cfg!(test) {
        return;
    }
    let files = std::fs::read_dir(pictures().join(level_read::looks::TEXTURES)).into_iter().flatten().flatten();
    for file in files {
        let written = file.metadata().and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
        if SystemTime::now().duration_since(written).is_ok_and(|old| old > PICTURE_KEPT) {
            // One that stays goes the next time.
            let _ = std::fs::remove_file(file.path());
        }
    }
}
