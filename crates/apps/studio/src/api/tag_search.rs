//! `tag.search`: tags found by plain words across every game Studio holds
//! (docs/apps/studio/agent-api/agent-api-methods.md, "Finding content by
//! name"): the open level's tags, every mounted map's (the Disc index) and
//! the tags tree with its imported Halo 1 (`halo1\`) and Halo 3 (`halo3\`)
//! tags. "halo 3 elites" finds `bipd:halo3\objects\characters\elite\elite`:
//! the game words pick the game, the type words the group, the rest match
//! the tag's name and path (a plural matches its singular). Each hit says
//! whether the open level holds it and the palette entry that places it,
//! which `place.scatter {item: {tag}}` uses.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::kinds;

/// Hits answered by default, and at most.
pub const LIMIT: usize = 10;
pub const MAX_LIMIT: usize = 50;

/// The groups a placement is made of: ranked above models, bitmaps and
/// sounds of the same name.
const OBJECTS: &[&str] = &[
    "bipd", "weap", "vehi", "scen", "eqip", "mach", "ctrl", "bloc", "crea", "ssce", "lifi",
];

/// Plain type words and the group each means.
const TYPE_WORDS: &[(&str, &str)] = &[
    ("biped", "bipd"),
    ("weapon", "weap"),
    ("gun", "weap"),
    ("vehicle", "vehi"),
    ("scenery", "scen"),
    ("equipment", "eqip"),
    ("powerup", "eqip"),
    ("machine", "mach"),
    ("device", "mach"),
    ("sound", "snd!"),
    ("bitmap", "bitm"),
    ("texture", "bitm"),
    ("shader", "shad"),
    ("model", "hlmt"),
    ("effect", "effe"),
];

/// Words that ask, count or point rather than name.
const STOP: &[&str] = &[
    "a", "an", "the", "some", "of", "in", "on", "at", "to", "me", "my", "and", "around", "here",
    "there", "near", "place", "put", "add", "spawn", "drop", "scatter", "few", "many", "tag",
    "tags", "please",
];

const SEARCH: MethodDef = def(
    m::TAG_SEARCH,
    "Find tags by plain words across every game Studio holds: the open level's tags, every mounted map's and the tags tree with its imported Halo 1 (halo1\\) and Halo 3 (halo3\\) tags, best first. `query` is words: game words (`halo 3`, `h3`, `halo 1`, `ce`, `halo 2`) pick the game, type words (biped, weapon, vehicle, scenery, equipment, machine, sound, bitmap, shader, model, effect) the group, and the rest must each match the tag's name or path (a plural matches its singular; numbers and words like place, some, around are ignored). `game` and `type` (a group such as bipd, or a type word) say the same as params. `placeable` keeps only tags the open level places now. Each hit: `tag` (tag:<group>:<path>, what place.scatter's item.tag, drop.apply and doc.open take), `game`, `maps` holding it (`here`: the open level does), and `palette` ({block, index}: the palette entry that places it here; null: this level cannot place it yet). Reads only",
    r#"{"query":"string","game?":"halo1|halo2|halo3","type?":"string","placeable?":"boolean","limit?":"integer (default 10, at most 50)"}"#,
    r#"{"query":"string","game":"string|null","types":"[string]","terms":"[string]","total":"integer","hits":"[{tag,group,path,name,game,maps:[string],map_count,here,palette:{block,index}|null,score}]","problems":"[string]"}"#,
    r#"{"query":"blaster"}"#,
);

pub struct TagSearch;

impl Provider for TagSearch {
    fn methods(&self) -> Vec<MethodDef> {
        vec![SEARCH]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        (method == m::TAG_SEARCH).then(|| {
            // `here` and the palette slots read the open map's tag document,
            // which a frame loads: a call between frames loads it too.
            app.sync_tags();
            search(app, &P(params))
        })
    }
}

/// The game a tag path is from: the importers keep Halo 1's and Halo 3's
/// tags under `halo1\` and `halo3\`.
pub fn game_of(path: &str) -> &'static str {
    let p = path.to_ascii_lowercase();
    if p.starts_with("halo3\\") || p.starts_with("halo3/") {
        "halo3"
    } else if p.starts_with("halo1\\") || p.starts_with("halo1/") {
        "halo1"
    } else {
        "halo2"
    }
}

/// A query read as words: the game, the groups and the name terms.
#[derive(Debug, Default, PartialEq)]
pub struct Wanted {
    pub game: Option<&'static str>,
    pub groups: Vec<String>,
    pub terms: Vec<String>,
}

fn game_word(word: &str, next: Option<&str>) -> Option<(&'static str, bool)> {
    let game = |n: &str| match n {
        "1" | "ce" => Some("halo1"),
        "2" => Some("halo2"),
        "3" => Some("halo3"),
        _ => None,
    };
    match word {
        "halo" => next.and_then(game).map(|g| (g, true)),
        "halo1" | "h1" | "ce" => Some(("halo1", false)),
        "halo2" | "h2" => Some(("halo2", false)),
        "halo3" | "h3" => Some(("halo3", false)),
        _ => None,
    }
}

/// The group a type word (or its plural) means.
fn type_word(word: &str) -> Option<&'static str> {
    singulars(word)
        .into_iter()
        .find_map(|w| TYPE_WORDS.iter().find(|(t, _)| *t == w).map(|(_, g)| *g))
}

/// A word and the singulars it may be the plural of.
fn singulars(word: &str) -> Vec<String> {
    let mut out = vec![word.to_owned()];
    if word.len() > 3 {
        if let Some(s) = word.strip_suffix("ies") {
            out.push(format!("{s}y"));
        }
        if let Some(s) = word.strip_suffix("es") {
            out.push(s.to_owned());
        }
        if let Some(s) = word.strip_suffix('s') {
            out.push(s.to_owned());
        }
    }
    out
}

/// Reads `text` as words: "place 10 halo 3 elites" is game halo3, term
/// elites.
pub fn parse(text: &str) -> Wanted {
    let lower = text.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|w| !w.is_empty())
        .collect();
    let mut w = Wanted::default();
    let mut i = 0;
    while i < words.len() {
        let word = words[i];
        i += 1;
        if let Some((game, two)) = game_word(word, words.get(i).copied()) {
            w.game = Some(game);
            if two {
                i += 1;
            }
            continue;
        }
        if word.chars().all(|c| c.is_ascii_digit()) || STOP.contains(&word) {
            continue;
        }
        if let Some(group) = type_word(word) {
            if !w.groups.iter().any(|g| g == group) {
                w.groups.push(group.to_owned());
            }
            continue;
        }
        w.terms.push(word.to_owned());
    }
    w
}

/// How well `term` names a tag: its leaf (the path's last part) first,
/// then a whole part of its path, then anywhere in the path.
fn term_score(term: &str, leaf: &str, path: &str) -> Option<i32> {
    singulars(term)
        .iter()
        .filter_map(|t| {
            let t = t.as_str();
            if leaf == t {
                Some(500)
            } else if leaf.starts_with(t) {
                Some(400)
            } else if leaf.contains(t) {
                Some(300)
            } else if path.split('\\').any(|part| part == t) {
                Some(250)
            } else if path.contains(t) {
                Some(150)
            } else {
                None
            }
        })
        .max()
}

/// The score of a tag for `w`, or `None` when it does not match: every
/// term must name it, and the game and groups must be its.
pub fn score(w: &Wanted, group: &str, path: &str) -> Option<i32> {
    let game = game_of(path);
    if w.game.is_some_and(|g| g != game) {
        return None;
    }
    if !w.groups.is_empty() && !w.groups.iter().any(|g| g.eq_ignore_ascii_case(group)) {
        return None;
    }
    let path = path.to_lowercase().replace('/', "\\");
    let leaf = path.rsplit('\\').next().unwrap_or(&path).to_owned();
    let mut total = 0;
    for term in &w.terms {
        total += term_score(term, &leaf, &path)?;
    }
    if OBJECTS.contains(&group) {
        total += 60;
    }
    // Of two equal names, the shorter path is the plainer tag.
    Some(total - (path.len() as i32).min(200) / 10)
}

#[derive(Default)]
struct Found {
    maps: BTreeSet<String>,
    here: bool,
}

fn search(app: &App, p: &P) -> Reply {
    let query = p.str("query")?.to_owned();
    let mut w = parse(&query);
    if let Some(g) = p.opt_str("game")? {
        let game = parse(g)
            .game
            .ok_or_else(|| err(code::INVALID_PARAMS, format!("game: halo1, halo2 or halo3, not {g:?}")))?;
        w.game = Some(game);
    }
    if let Some(t) = p.opt_str("type")? {
        let t = t.to_lowercase();
        let group = type_word(&t).map(str::to_owned).unwrap_or(t);
        w.groups = vec![group];
    }
    if w.terms.is_empty() && w.groups.is_empty() && w.game.is_none() {
        return Err(err(code::INVALID_PARAMS, format!("query: {query:?} names nothing to find")));
    }
    let limit = p.opt_usize("limit")?.unwrap_or(LIMIT).clamp(1, MAX_LIMIT);
    let placeable = p.bool("placeable")?;

    // Every tag by (group, path), with the maps that hold it.
    let mut found: BTreeMap<(String, String), Found> = BTreeMap::new();
    let mut problems = Vec::new();
    let open = app.loaded_map().or_else(|| app.session.map_name()).map(str::to_owned);
    let mut ids = BTreeMap::new();
    for t in app.tags.tags() {
        if t.name.starts_with('#') {
            continue;
        }
        let key = (kinds::group_id(t.group), t.name.clone());
        ids.insert(key.clone(), t.id);
        let f = found.entry(key).or_default();
        f.here = true;
        if let Some(map) = &open {
            f.maps.insert(map.clone());
        }
    }
    {
        let mut cache = app.disc_index.borrow_mut();
        let index = cache.index(app);
        problems.extend(index.problems.iter().cloned());
        for row in &index.rows {
            let f = found.entry((row.group.clone(), row.path.clone())).or_default();
            f.maps.insert(row.map.clone());
        }
    }
    match crate::app::assets::tree(&app.tags_root()) {
        Ok(tree) => {
            for (key, versions) in tree {
                let f = found.entry((kinds::group_id(key.group), key.path.clone())).or_default();
                f.maps.extend(versions.into_values().flatten());
            }
        }
        // No tree is no imported tags: the maps still answer.
        Err(e) => problems.push(e),
    }

    let mut ranked: Vec<(i32, &(String, String), &Found, Option<(scenario_edit::BlockKind, usize)>)> = found
        .iter()
        .filter_map(|(key, f)| {
            let mut s = score(&w, &key.0, &key.1)?;
            let slot = ids.get(key).and_then(|id| app.palette_slot(*id));
            if slot.is_some() {
                s += 100;
            } else if placeable {
                return None;
            }
            Some((s, key, f, slot))
        })
        .collect();
    let total = ranked.len();
    ranked.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(b.1)));
    ranked.truncate(limit);
    let hits: Vec<Value> = ranked
        .into_iter()
        .map(|(s, (group, path), f, slot)| {
            json!({
                "tag": format!("tag:{group}:{path}"),
                "group": group,
                "path": path,
                "name": crate::app::tag_tree::leaf(path),
                "game": game_of(path),
                "maps": f.maps.iter().take(5).collect::<Vec<_>>(),
                "map_count": f.maps.len(),
                "here": f.here,
                "palette": slot.map(|(kind, index)| json!({
                    "block": super::params::block_name(kind),
                    "index": index,
                })),
                "score": s,
            })
        })
        .collect();
    Ok(json!({
        "query": query,
        "game": w.game,
        "types": w.groups,
        "terms": w.terms,
        "total": total,
        "hits": hits,
        "problems": problems,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_words_pick_the_game_the_type_and_the_name() {
        assert_eq!(
            parse("place 10 Halo 3 elites"),
            Wanted { game: Some("halo3"), groups: vec![], terms: vec!["elites".into()] }
        );
        assert_eq!(
            parse("h1 warthog vehicles"),
            Wanted { game: Some("halo1"), groups: vec!["vehi".into()], terms: vec!["warthog".into()] }
        );
        assert_eq!(parse("battle_rifle").terms, ["battle_rifle"]);
    }

    #[test]
    fn a_plural_finds_its_tag_and_the_object_ranks_first() {
        let w = parse("halo 3 elites");
        let bipd = score(&w, "bipd", "halo3\\objects\\characters\\elite\\elite").unwrap();
        let hlmt = score(&w, "hlmt", "halo3\\objects\\characters\\elite\\elite").unwrap();
        assert!(bipd > hlmt, "{bipd} {hlmt}");
        // Another game's elite is not a hit.
        assert_eq!(score(&w, "bipd", "objects\\characters\\elite\\elite"), None);
        // Halo 2's own is, without a game word.
        assert!(score(&parse("elites"), "bipd", "objects\\characters\\elite\\elite").is_some());
        // A name that matches only part of the path ranks below the leaf.
        let leaf = score(&parse("grunt"), "bipd", "objects\\characters\\grunt\\grunt").unwrap();
        let part = score(&parse("grunt"), "bipd", "objects\\characters\\grunt\\fx\\heavy").unwrap();
        assert!(leaf > part);
    }

    #[test]
    fn games_come_from_the_importers_folders() {
        assert_eq!(game_of("halo3\\objects\\weapons\\rifle\\assault_rifle\\assault_rifle"), "halo3");
        assert_eq!(game_of("halo1\\weapons\\assault rifle\\assault rifle"), "halo1");
        assert_eq!(game_of("objects\\weapons\\rifle\\battle_rifle\\battle_rifle"), "halo2");
    }
}
