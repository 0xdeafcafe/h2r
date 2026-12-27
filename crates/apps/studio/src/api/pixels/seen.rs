//! `pixels.seen`: the object that wears the picture in front, everywhere it
//! is seen (`app::bitmap_preview`, `app::in_hands::seen`). The Picture page's
//! pane has the same. docs/apps/studio/agent-api/agent-api-workspace.md,
//! "Pixels".

use serde_json::{Value, json};
use studio_proto::method as m;

use super::{bad, no_doc, open};
use crate::App;
use crate::app::in_hands::seen::{Way, Wears};
use crate::api::{MethodDef, P, Reply, RpcError, def};
use crate::app::bitmap_preview::{FarPaint, NONE, Subject, User, looks, thing_of, things};
use crate::app::model_view::Orbit;

pub(super) const SEEN: MethodDef = def(
    m::PIXELS_SEEN,
    "The object that wears the picture in front, everywhere the game shows it. A weapon has four `ways`: hands (its own model for whoever holds it, in the hands of `player`), held (in the hand of someone else), ground, and far (the copy that is drawn from far away); another object has the last two. Each says how many `faces` it has, and in `wears` whether it shows the same picture, a picture of its own (`picture` and its `size`) or none; `lacks` is why it is not just as in the game, `why` why it is not seen that way at all. A weapon with no arms or pose is seen in your hands as it lies, and `set_up` is the field of the object's tag that has them (a list, for tag.elements and tag.set). `models` and `pictures` count the different ones among them. `painted`, on the one with a picture of its own from far, says whether that has what is painted on the picture in front: no, behind (more was painted since) or yes; it is left out when nothing is painted. `paint_far` puts it there first, as one step in a layer of its own (`From <name>`, made again each time), taken over by its place on the thing: `far` is the tag of the picture that took it, for pixels.save, and the picture in front stays. `players` are who can hold it: the players it has hands for, then, numbered from 100, whoever in this level is given it. `way` and `player` of pixels.view and bitmap.preview show one of them on the page, to paint on. `out` writes them side by side as one PNG (outside Git), each `size` large, the paint that is not saved on them; `at` is where in it each one starts. With `game` those the game's renderer can draw are its own, glow and shine and all, at `seconds` on the clock of what moves in them, and `game` in each way says which are; the others, and all without it, are drawn by their colours: see bitmap.preview. `worn_by` is all of this level that wears the picture, models and the level's own surfaces: `thing` names each, `placed` says the level's palettes have it, and the one that is `on` is what the page paints on and what the ways are of. `thing` puts another on first. A picture that only surfaces wear has no ways, and `why` says so",
    r#"{"tag?":"string (bitm:<path>; opened when it is not the document)","thing?":"string (of worn_by)","player?":"integer (of players)","paint_far?":"boolean (default false)","size?":"[w, h] (16 to 2048, default [360, 240])","game?":"boolean (default false)","seconds?":"number (default 0)","out?":"string (a PNG path outside Git)"}"#,
    r#"{"tag":"string","object":"string (group:path)","models":"integer","pictures":"integer","players":"[{player,name,on}]","ways":"[{way,title,faces?,wears?:same|other|none,picture?,size?,painted?:no|behind|yes,lacks?,set_up?,why?,at?:[x,y],game?}]","way":"string|null","worn_by":"[{thing,name,surface,placed,on}]","why?":"string","far?":"string (bitm:<path>)","file?":"string"}"#,
    r#"{"tag":"bitm:objects\\weapons\\multiplayer\\pogo\\unsc\\pogo_unsc","size":[96,64],"out":"$OUT/seen.png"}"#,
);

/// Between two of the pictures in the file.
const GAP: usize = 4;

/// The way and who holds it that `p` asks for, and how that is looked at.
pub(super) fn way_of(p: &P) -> Result<Option<(Way, Orbit)>, RpcError> {
    let Some(id) = p.opt_str("way")? else { return Ok(None) };
    let way = Way::parse(id).ok_or_else(|| bad(format!("way {id:?}: hands, held, ground or far")))?;
    Ok(Some((way, looks(way))))
}

/// Has the page show the way that was asked for.
pub(super) fn show(app: &mut App, p: &P, way: Option<Way>) -> Result<(), RpcError> {
    if let Some(player) = p.opt_usize("player")? {
        holder(app, player)?;
    }
    way.map_or(Ok(()), |way| app.bitmap_see(way).map_err(bad))
}

fn holder(app: &mut App, player: usize) -> Result<(), RpcError> {
    let ways = app.bitmap_ways_now().map_err(bad)?;
    if !ways.players.iter().any(|(n, _)| *n == player) {
        let all: Vec<String> = ways.players.iter().map(|(n, name)| format!("{n} ({name})")).collect();
        return Err(bad(format!("player {player}: {}", if all.is_empty() { "nobody can hold it".to_owned() } else { all.join(", ") })));
    }
    app.bitmap_held_by(player);
    Ok(())
}

pub(super) fn seen(app: &mut App, p: &P) -> Reply {
    let before = app.pixels.tag.clone();
    open(app, p)?;
    let tag = app.pixels.tag.clone().unwrap_or_default();
    if before.as_deref() != Some(tag.as_str()) {
        app.bitmap_preview.recall(&tag);
    }
    app.pixels_doc().map_err(no_doc)?;
    let size = super::size_of(p, [360, 240])?;
    if let Some(thing) = p.opt_str("thing")? {
        let users = app.bitmap_users(&tag).map_err(bad)?;
        if !users.iter().any(|u| u.key() == thing) {
            return Err(bad(format!("thing {thing:?} does not wear it: see worn_by")));
        }
        app.bitmap_preview.pick(&tag, Subject::User(thing.to_owned()));
    }
    let users = app.bitmap_users(&tag).unwrap_or_default();
    let on = thing_of(&users, &app.bitmap_preview_subject(&users)).map(User::key);
    let worn_by = things(&users).into_iter().map(|u| {
        let key = u.key();
        let on = on.as_ref() == Some(&key);
        json!({"thing": key, "name": u.label(), "surface": u.surface.is_some(), "placed": u.in_scenario, "on": on})
    });
    let worn_by: Vec<Value> = worn_by.collect();
    // What only the level wears is seen where it is.
    if !worn_by.is_empty() && users.iter().all(|u| u.surface.is_some()) {
        return Ok(json!({"tag": tag, "object": null, "models": 0, "pictures": 0, "players": [], "ways": [], "way": null, "worn_by": worn_by, "why": NONE}));
    }
    show(app, p, None)?;
    let far = if p.bool("paint_far")? { Some(app.bitmap_paint_far().map_err(bad)?) } else { None };
    let ways = app.bitmap_ways_now().map_err(bad)?;
    let object = app.shown_tags().tag(ways.object).map(|t| format!("{}:{}", tags::defs::fourcc_text(t.group), ways.path));
    let each = ways.each.iter().map(|(way, sight)| {
        let mut row = json!({"way": way.id(), "title": ways.title(*way)});
        match sight {
            Err(why) => row["why"] = json!(why),
            Ok(sight) => {
                row["faces"] = json!(sight.faces);
                row["wears"] = json!(match &sight.wears {
                    Wears::Same(_) => "same",
                    Wears::Other { .. } => "other",
                    Wears::Nothing => "none",
                });
                if let Wears::Other { picture, size, .. } = &sight.wears {
                    row["picture"] = json!(format!("bitm:{picture}"));
                    row["size"] = json!(size);
                    if *way == Way::Far
                        && let Some(is) = app.bitmap_far(picture)
                    {
                        row["painted"] = json!(match is {
                            FarPaint::Not => "no",
                            FarPaint::Behind => "behind",
                            FarPaint::There => "yes",
                        });
                    }
                }
                if let Some(why) = &sight.lacks {
                    row["lacks"] = json!(why);
                }
                if let Some(field) = ways.set_up(*way) {
                    row["set_up"] = json!(field);
                }
            }
        }
        row
    });
    let mut rows: Vec<Value> = each.collect();
    let mut out = json!({
        "tag": tag,
        "object": object,
        "models": ways.counts[0],
        "pictures": ways.counts[1],
        "players": ways.players.iter().map(|(n, name)| json!({"player": n, "name": name, "on": ways.player == Some(*n)})).collect::<Vec<_>>(),
        "way": app.bitmap_way(&users).map(Way::id),
        "worn_by": worn_by,
    });
    if let Some(tag) = far {
        out["far"] = json!(tag);
    }
    if let Some(file) = p.opt_str("out")? {
        let seconds = p.opt_f32("seconds")?.unwrap_or(0.0).max(0.0);
        let stills = if p.bool("game")? { app.bitmap_card_stills(&ways, size, f64::from(seconds)) } else { Vec::new() };
        let done: Vec<Way> = stills.iter().map(|(way, _)| *way).collect();
        let (plain, _) = app.bitmap_cards(&ways, size, usize::MAX, &done).map_err(bad)?;
        let card = |way: &Way| {
            let still = stills.iter().find(|(w, _)| w == way).map(|(_, s)| &s.rgba[..]);
            still.or_else(|| plain.iter().find(|(w, _)| w == way).map(|(_, p)| &p.rgba[..]))
        };
        let cards: Vec<(Way, &[u8])> = ways.each.iter().filter_map(|(way, _)| Some((*way, card(way)?))).collect();
        let [w, h] = size.map(|v| v as usize);
        let wide = (cards.len() * (w + GAP)).saturating_sub(GAP).max(1);
        let mut all = vec![0u8; wide * h * 4];
        for (n, (way, rgba)) in cards.iter().enumerate() {
            let x = n * (w + GAP);
            for (to, from) in all.chunks_exact_mut(wide * 4).zip(rgba.chunks_exact(w * 4)) {
                to[x * 4..(x + w) * 4].copy_from_slice(from);
            }
            if let Some(row) = rows.iter_mut().find(|r| r["way"] == way.id()) {
                row["at"] = json!([x, 0]);
                row["game"] = json!(done.contains(way));
            }
        }
        let png = crate::app::plan_draft::encode_png(&all, [wide as u32, h as u32]).map_err(bad)?;
        super::write_png(file, &png)?;
        out["file"] = json!(file);
    }
    out["ways"] = Value::Array(rows);
    Ok(out)
}
