//! `voice.inventory` ([`super::Provider`], registered in [`super::seams`]):
//! what the sources hold for voice datasets, read only, over
//! `app::voice_inventory`. docs/apps/studio/agent-api/agent-api-media.md,
//! "Voices"; docs/apps/studio/voice-cloning.md, "Inventory".

use agent_proto::RpcError;
use serde_json::Value;
use studio_proto::{code, method as m};

use super::voice::{flag, voice_error};
use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::voice::dataset::TextFrom;
use crate::voice::inventory::{List, MOST_PAGE, Query};

/// The provider.
#[derive(Default)]
pub struct VoiceInventory;

const INVENTORY: MethodDef = def(
    m::VOICE_INVENTORY,
    "What the sources hold for voice datasets, read only: every dialogue sound of the open disc's maps and of the level store's Halo 1 and Halo 3 levels, run through the dataset builder's cleaning and its pairing with the map's subtitles, with the transcripts the datasets' manifests already have. Split by game (with alignment: exact, normalised and fuzzy string id matches, ambiguous tags and contested subtitles, unmatched clips and subtitles; coverage, paired seconds over usable seconds and by count; the cleaning's drops by reason), by map and by character, and a page of rows (`list`: clips, ambiguous, unmatched_subtitles or unmatched_clips). Filters: game (key or name), map, character, text (subtitle, asr, pending or none), ambiguous_only. The first call starts the read (state `reading`, maps done of total); `wait` returns when it ends; `refresh` reads again. The report is kept in memory. Counts, durations, tag paths, string id names and scores only: no subtitle or transcript text, except `detail` {tag, perm}, one clip with its own text. Writes nothing: no dataset, manifest, transcript or cache file, no sidecar, no training",
    r#"{"game?":"string (halo1, halo2, halo3 or a game's name)","map?":"string","character?":"string (a voice id, code:<speaker> or folder:<path>)","text?":"string (subtitle, asr, pending or none)","ambiguous_only?":"boolean","list?":"string (clips, ambiguous, unmatched_subtitles, unmatched_clips; default clips)","offset?":"integer","limit?":"integer (1 to 500, default 50)","refresh?":"boolean","wait?":"boolean (default false)","detail?":"{tag:string,perm?:integer}"}"#,
    r#"{"state":"none|reading|ready|failed","progress?":"{done,total,map,elapsed_ms} (maps read of all, while reading)","why?":"string","read_at_ms?":"integer","took_ms?":"integer","total":"{tags,clips,seconds,maps,kept:{clips,seconds},text:{subtitle,asr,pending,none:{clips,seconds}},alignment:{exact,normalised,fuzzy,unmatched_clips,ambiguous_tags,subtitles,unmatched_subtitles,contested_subtitles},coverage:{paired_seconds,usable_seconds,by_seconds,paired,usable,by_count},dropped:{decode,silent,too_short,too_long,clipped,radio}}","games":"[{game,name,maps,...total's fields}]","maps":"[{game,map,clips,kept,kept_seconds,subtitle,asr,pending,none,coverage}]","characters":"[{game,character,clips,kept,kept_seconds,subtitle,asr,pending,none,coverage}]","rows":"{list,total,offset,limit,items:[clip {game,map,tag,perm,id,character,duration_ms,state:kept|dropped,dropped,text_from,match:{string_id,kind,score}|null,candidates,ambiguous} | ambiguous {kind:tag,tag,permutations,candidates:[{string_id,kind,score}]} or {kind:subtitle,string_id,claimed_by:[{tag,kind,score}]} | unmatched subtitle {game,map,string_id}]}","maps_failed":"[{map,why}]","filter":"{min_ms,max_ms,...}","detail?":"{...a clip row, permutations, paired, candidates, text}"}"#,
    r#"{"game":"halo2","ambiguous_only":true,"wait":true}"#,
);

fn text_of(s: &str) -> Result<TextFrom, RpcError> {
    TextFrom::parse(s).ok_or_else(|| err(code::INVALID_PARAMS, format!("text: subtitle, asr, pending or none, not {s:?}")))
}

/// A game by its key, its name or a word for it (`ce`, `h3`).
fn game_of(s: &str) -> String {
    game_registry::of_word(s).map_or_else(|| s.to_owned(), |g| g.key().to_owned())
}

fn query(p: &P) -> Result<Query, RpcError> {
    let list = match p.opt_str("list")? {
        None => List::Clips,
        Some(s) => List::parse(s).ok_or_else(|| {
            err(code::INVALID_PARAMS, format!("list: clips, ambiguous, unmatched_subtitles or unmatched_clips, not {s:?}"))
        })?,
    };
    let limit = p.opt_usize("limit")?.unwrap_or(0);
    if limit > MOST_PAGE {
        return Err(err(code::INVALID_PARAMS, format!("limit: 1 to {MOST_PAGE}")));
    }
    Ok(Query {
        game: p.opt_str("game")?.map(game_of),
        map: p.opt_str("map")?.map(str::to_owned),
        character: p.opt_str("character")?.map(str::to_owned),
        text: p.opt_str("text")?.map(text_of).transpose()?,
        ambiguous_only: flag(p, "ambiguous_only", false)?,
        list,
        offset: p.opt_usize("offset")?.unwrap_or(0),
        limit,
    })
}

fn inventory(app: &mut App, p: &P) -> Reply {
    let q = query(p)?;
    let mut v = app
        .voice_inventory(&q, flag(p, "refresh", false)?, flag(p, "wait", false)?)
        .map_err(voice_error)?;
    if let Some(d) = p.get("detail") {
        let tag = d["tag"]
            .as_str()
            .ok_or_else(|| err(code::INVALID_PARAMS, "detail: {tag, perm}, tag a snd! path"))?;
        let perm = match &d["perm"] {
            Value::Null => 0,
            x => x.as_u64().ok_or_else(|| err(code::INVALID_PARAMS, "detail.perm: an integer"))? as usize,
        };
        v["detail"] = app.voice_inventory_detail(tag, perm).map_err(voice_error)?;
    }
    Ok(v)
}

impl Provider for VoiceInventory {
    fn methods(&self) -> Vec<MethodDef> {
        vec![INVENTORY]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            m::VOICE_INVENTORY => inventory(app, &p),
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests;
