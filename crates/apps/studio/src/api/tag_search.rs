//! `tag.search`: tags found by plain words across every game Studio holds
//! (docs/apps/studio/agent-api/agent-api-methods-tags.md, "Finding content by name"):
//! the open level's tags, every mounted map's (the Disc index) and
//! the tags tree with its imported Halo 1 (`halo1\`) and Halo 3 (`halo3\`)
//! tags. "halo 3 elites" finds `bipd:halo3\objects\characters\elite\elite`:
//! the game words pick the game, the type words the group, the rest match
//! the tag's name and path (a plural matches its singular). Converted
//! tags also come from the tree's converted stores
//! ([`crate::app::cross_game`]), which the Halo 2 manifests do not list.
//! Each hit says whether the open level holds it, the palette entry that
//! places it, whether `place.scatter {item: {tag}}` can place it and
//! whether it can be used, with the reason.

use std::collections::{BTreeMap, BTreeSet};

use ::tags::repo::TagKey;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::cross_game::{Availability, Candidate, Converted, Discovery};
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
    "Find tags by plain words across every game ick holds: the open level's tags, every mounted map's and the tags tree with its imported Halo 1 (halo1\\) and Halo 3 (halo3\\) tags and every converted level's, best first. `query` is words: game words (`halo 3`, `h3`, `halo 1`, `ce`, `halo 2`) pick the game, type words (biped, weapon, vehicle, scenery, equipment, machine, sound, bitmap, shader, model, effect) the group, and the rest must each match the tag's name or path (a plural matches its singular; numbers and words like place, some, around are ignored). `game` and `type` (a group such as bipd, or a type word) say the same as params. `placeable` keeps only tags the open level can place. Each hit: `tag` (tag:<group>:<path>, what place.scatter's item.tag, drop.apply and doc.open take), `game`, `maps` holding it (`here`: the open level does), `palette` ({block, index}: the palette entry that places it here; null: no palette lists it) and `placeable` (the open level can place it: a palette lists it, or takes it as a new entry in the same undo step), `availability` (in_scenario, available: a Halo 2 map holds it and tag.take's preflight counts what it brings, check_required: a converted level holds it, blocked) with its `reason`, and `provenance` ({game, map, source, variant, converter}) of the converted levels holding it. A converted tag cannot be written into a Halo 2 package yet. Reads only",
    r#"{"query":"string","game?":"halo1|halo2|halo3","type?":"string","placeable?":"boolean","limit?":"integer (default 10, at most 50)"}"#,
    r#"{"query":"string","game":"string|null","types":"[string]","terms":"[string]","total":"integer","hits":"[{tag,group,path,name,game,maps:[string],map_count,here,palette:{block,index}|null,placeable,availability,reason,provenance:[{game,map,source,variant,converter}],score}]","problems":"[string]"}"#,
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

/// The game a tag path is from: the registered game whose store keys it is
/// under (`game_registry::Store::key_prefix`, `halo1\`; either slash), else
/// the host's. Empty with no game registered.
pub fn game_of(path: &str) -> &'static str {
    let p = path.replace('/', "\\");
    let under = |prefix: &str| p.get(..prefix.len()).is_some_and(|h| h.eq_ignore_ascii_case(prefix));
    let game = game_registry::stores().into_iter().find(|(_, s)| under(s.key_prefix)).map(|(g, _)| g).or_else(game_registry::host);
    game.map_or("", |g| g.key())
}

/// A query read as words: the game, the groups and the name terms.
#[derive(Debug, Default, PartialEq)]
pub struct Wanted {
    pub game: Option<&'static str>,
    pub groups: Vec<String>,
    pub terms: Vec<String>,
}

/// The registered game `word` names, by itself or with the word after it
/// ("halo 3"; `game_registry::of_word`): its key, and whether it took the
/// next word.
fn game_word(word: &str, next: Option<&str>) -> Option<(&'static str, bool)> {
    if let Some(n) = next
        && let Some(g) = game_registry::of_word(&format!("{word} {n}"))
    {
        return Some((g.key(), true));
    }
    game_registry::of_word(word).map(|g| (g.key(), false))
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

/// How well a term, one of `forms` (it and its singulars), names a tag:
/// its leaf (the path's last part) first, then a whole part of its path,
/// then anywhere in the path.
fn term_score(forms: &[String], leaf: &str, path: &str) -> Option<i32> {
    forms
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

/// A question ready to be put to many tags: a level's rows run to
/// hundreds of thousands, so each term's forms are made once.
struct Scorer<'a> {
    wanted: &'a Wanted,
    terms: Vec<Vec<String>>,
    /// The path being scored, in lower case.
    path: String,
}

impl<'a> Scorer<'a> {
    fn new(wanted: &'a Wanted) -> Self {
        Self { wanted, terms: wanted.terms.iter().map(|t| singulars(t)).collect(), path: String::new() }
    }

    /// The score of a tag, or `None` when it does not match: every term
    /// must name it, and the game and groups must be its.
    fn score(&mut self, group: &str, path: &str) -> Option<i32> {
        let w = self.wanted;
        if !w.groups.is_empty() && !w.groups.iter().any(|g| g.eq_ignore_ascii_case(group)) {
            return None;
        }
        if w.game.is_some_and(|g| g != game_of(path)) {
            return None;
        }
        self.path.clear();
        if path.is_ascii() {
            self.path.push_str(path);
            self.path.make_ascii_lowercase();
        } else {
            self.path = path.to_lowercase();
        }
        if self.path.contains('/') {
            self.path = self.path.replace('/', "\\");
        }
        let path = self.path.as_str();
        let leaf = path.rsplit('\\').next().unwrap_or(path);
        let mut total = 0;
        for forms in &self.terms {
            total += term_score(forms, leaf, path)?;
        }
        if OBJECTS.contains(&group) {
            total += 60;
        }
        // Of two equal names, the shorter path is the plainer tag.
        Some(total - (path.len() as i32).min(200) / 10)
    }
}

/// The score of one tag for `w` ([`Scorer::score`]).
#[cfg(test)]
pub fn score(w: &Wanted, group: &str, path: &str) -> Option<i32> {
    Scorer::new(w).score(group, path)
}

#[derive(Default)]
struct Found {
    maps: BTreeSet<String>,
    here: bool,
    /// The extracted tree holds it: as main content, or only as variants.
    main: bool,
    variant_only: bool,
}

/// Whether a hit can be used in the open level, and why.
fn availability(key: Option<&TagKey>, f: &Found, converted: &Converted) -> (Availability, String) {
    if f.here {
        return (Availability::InScenario, "the open level holds it".to_owned());
    }
    if f.main {
        return (
            Availability::Available,
            "an extracted Halo 2 map holds it: tag.take's preflight counts what it brings".to_owned(),
        );
    }
    if let Some(key) = key.filter(|k| converted.tags.contains_key(k)) {
        return converted.judge(key);
    }
    let why = if f.variant_only {
        "the extracted maps hold only variants of it: a take needs main content"
    } else {
        "not in the extracted tags tree (workspace.extract), so it cannot be taken"
    };
    (Availability::Blocked, why.to_owned())
}

/// Every tag `w` names across the open level, the mounted maps, the tags
/// tree and the converted stores, best first.
fn discover(app: &App, w: &Wanted, placeable: bool, limit: usize) -> Discovery {
    // Every tag by (group, path), with the maps that hold it.
    let mut found: BTreeMap<(String, String), Found> = BTreeMap::new();
    // Only a tag the words name is kept.
    let mut scorer = Scorer::new(w);
    let mut problems = Vec::new();
    let open = app.loaded_map().or_else(|| app.session.map_name()).map(str::to_owned);
    let mut ids = BTreeMap::new();
    for t in app.tags.tags() {
        if t.name.starts_with('#') {
            continue;
        }
        let group = kinds::group_id(t.group);
        if scorer.score(&group, &t.name).is_none() {
            continue;
        }
        let key = (group, t.name.clone());
        ids.insert(key.clone(), t.id);
        let f = found.entry(key).or_default();
        f.here = true;
        if let Some(map) = &open {
            f.maps.insert(map.clone());
        }
    }
    // Halo 1's and Halo 3's tags are in no Halo 2 manifest or mounted map:
    // a query naming either game is answered without reading those, which
    // costs every manifest of the tree per call.
    let converted_only = matches!(w.game, Some("halo1" | "halo3"));
    if !converted_only {
        {
            let mut cache = app.disc_index.borrow_mut();
            let index = cache.index(app);
            problems.extend(index.problems.iter().cloned());
            for row in &index.rows {
                if scorer.score(&row.group, &row.path).is_none() {
                    continue;
                }
                let f = found.entry((row.group.clone(), row.path.clone())).or_default();
                f.maps.insert(row.map.clone());
            }
        }
        let mut hold = |key: &TagKey, main: bool, maps: &mut dyn Iterator<Item = String>| {
            let f = found.entry((kinds::group_id(key.group), key.path.clone())).or_default();
            f.main |= main;
            f.variant_only |= !main;
            f.maps.extend(maps);
        };
        // The index has every manifest read already. Without it they are
        // read here, some seconds for the whole disc.
        let tree = match app.index_now() {
            Some(index) => {
                for key in index.object_keys(None) {
                    if scorer.score(&kinds::group_id(key.group), &key.path).is_none() {
                        continue;
                    }
                    let versions = index.variants(key);
                    let main = versions.iter().any(|(variant, _)| variant.is_none());
                    hold(key, main, &mut versions.into_iter().flat_map(|(_, maps)| maps));
                }
                Ok(())
            }
            None => crate::app::assets::tree(&app.tags_root()).map(|tree| {
                for (key, versions) in tree {
                    if scorer.score(&kinds::group_id(key.group), &key.path).is_none() {
                        continue;
                    }
                    hold(&key, versions.contains_key(&None), &mut versions.into_values().flatten());
                }
            }),
        };
        match tree {
            Ok(()) => {}
            // No tree is no imported tags: the maps still answer.
            Err(e) => problems.push(e),
        }
    }
    // Nor is the converted stores' index read for Halo 2 alone.
    let converted = if w.game == Some("halo2") {
        Default::default()
    } else {
        app.converted_tags()
    };
    problems.extend(converted.problems.iter().cloned());
    for (key, held) in &converted.tags {
        let group = kinds::group_id(key.group);
        if scorer.score(&group, &key.path).is_none() {
            continue;
        }
        let f = found.entry((group, key.path.clone())).or_default();
        f.maps.extend(held.iter().filter(|p| !p.source.is_empty()).map(|p| p.map_name()));
    }

    let mut hits: Vec<Candidate> = found
        .into_iter()
        .filter_map(|((group, path), f)| {
            let mut s = scorer.score(&group, &path)?;
            let slot = ids.get(&(group.clone(), path.clone())).and_then(|id| app.palette_slot(*id));
            if slot.is_some() {
                s += 100;
            } else if placeable {
                return None;
            }
            // `group_id` drops a code's trailing spaces (`sky `): put them back.
            let key = ::workspace::edits::parse_key(&format!("{group:<4}:{path}")).ok()?;
            let (availability, reason) = availability(Some(&key), &f, &converted);
            let provenance = converted.tags.get(&key).cloned().unwrap_or_default();
            Some(Candidate {
                game: game_of(&path),
                maps: f.maps,
                here: f.here,
                slot,
                provenance,
                availability,
                reason,
                score: s,
                key,
            })
        })
        .collect();
    let total = hits.len();
    hits.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| (a.key.group.0, &a.key.path).cmp(&(b.key.group.0, &b.key.path)))
    });
    hits.truncate(limit);
    Discovery { hits, total, problems }
}

impl App {
    /// `tag.search` for the window's pickers: `query` read as [`parse`]
    /// reads it.
    pub fn cross_search(&mut self, query: &str, limit: usize) -> Result<Discovery, String> {
        let w = parse(query);
        if w.terms.is_empty() && w.groups.is_empty() && w.game.is_none() {
            return Err(format!("{query:?} names nothing to find"));
        }
        self.sync_tags();
        Ok(discover(self, &w, false, limit))
    }
}

fn hit_json(c: &Candidate) -> Value {
    let group = kinds::group_id(c.key.group);
    let path = &c.key.path;
    json!({
        "tag": format!("tag:{group}:{path}"),
        "group": group,
        "path": path,
        "name": crate::app::tag_tree::leaf(path),
        "game": c.game,
        "maps": c.maps.iter().take(5).collect::<Vec<_>>(),
        "map_count": c.maps.len(),
        "here": c.here,
        "palette": c.slot.filter(|slot| slot.add.is_none()).map(|slot| json!({
            "block": super::params::block_name(slot.kind),
            "index": slot.index,
        })),
        "placeable": c.slot.is_some(),
        "availability": c.availability.id(),
        "reason": c.reason,
        "provenance": c.provenance.iter().take(5).map(|p| p.json()).collect::<Vec<_>>(),
        "score": c.score,
    })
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
    let found = discover(app, &w, p.bool("placeable")?, limit);
    Ok(json!({
        "query": query,
        "game": w.game,
        "types": w.groups,
        "terms": w.terms,
        "total": found.total,
        "hits": found.hits.iter().map(hit_json).collect::<Vec<_>>(),
        "problems": found.problems,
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

    #[test]
    fn a_converted_level_is_found_from_a_halo2_app_with_its_compatibility() {
        use crate::app::graph::tests::Temp;
        let t = Temp::new("cross-search");
        let mut app = App::new();
        app.set_data_root(t.path("data"));
        let store = app.tags_root().join("halo3");
        std::fs::create_dir_all(store.join("levels")).unwrap();
        std::fs::write(
            store.join("levels/guardian.toml"),
            "stem = \"guardian\"\nkind = \"multiplayer\"\nsource = \"disc\"\nsandbox = \"halo2\"\nscenario = 'scnr:halo3\\levels\\multi\\guardian\\guardian'\n",
        )
        .unwrap();
        std::fs::write(store.join("index"), "scen\thalo3\\objects\\minilift\t00\tdisc\tguardian\t61\t-\n").unwrap();

        let found = app.cross_search("halo 3 minilift", 10).unwrap();
        assert_eq!(found.total, 1, "{:?}", found.problems);
        // The missing Halo 2 tree was not read.
        assert!(found.problems.is_empty(), "{:?}", found.problems);
        let hit = &found.hits[0];
        assert_eq!((hit.game, hit.availability), ("halo3", Availability::CheckRequired));
        assert_eq!(hit.maps.iter().collect::<Vec<_>>(), ["halo3_guardian"]);
        assert_eq!(hit.provenance[0].source, "disc");
        assert_eq!(hit_json(hit)["availability"], "check_required");
        assert_eq!(app.cross_search("halo 1 minilift", 10).unwrap().total, 0);

        // A three-letter group keeps its hit.
        std::fs::write(store.join("index"), "736b7920\thalo3\\sky\\sky\t00\tdisc\tguardian\t61\t-\n").unwrap();
        assert_eq!(app.cross_search("halo 3 sky", 10).unwrap().hits[0].key.group.0, *b"sky ");
    }

}
