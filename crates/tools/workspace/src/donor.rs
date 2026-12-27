//! A converted Halo 1 or Halo 3 level as a take's donor
//! (docs/tools/workspace/tag-workspace.md, "Taking from a converted level").
//!
//! A converted level is not a manifest of the tree: its tags are the store's
//! main files under `halo1\` and `halo3\`, and the level reads some keys at
//! a variant beside the main file (`LevelEntry::variants`; the main file is
//! often another level's or an older converter's copy). A take from it names
//! the level by its map name (`halo3_guardian`), and every reader here goes
//! through the level's own view ([`level_store::View`]), so the tag taken is the
//! copy the level plays, never the main file in its place.
//!
//! | Step | Here | Reads |
//! |---|---|---|
//! | The donor | [`find`] | `<tree>/<game>/levels/<stem>.toml`, the game's `revision` |
//! | The closure over a map | [`reach`] (Studio's preflight and write, and the build) | the level's view, stopping at the tags the map holds |
//! | The build's layer | [`Layer`] ([`take_layer`]) | the closure's added tags only, each at the level's copy |
//!
//! [`reach`] adds to [`reach::reach`]'s blockers what a converted copy
//! needs: a tag the map holds is the map's own, so where the map holds
//! another copy of a converted game's key than the level reads, the take is
//! refused, named (two copies of one key cannot both be the map's). A Halo 2
//! key the level reads at its own variant is listed as a note: the map keeps
//! its Halo 2 tag. A level converted for another sandbox than Halo 2's is a
//! note too. Nothing is substituted quietly: what is not the level's copy is
//! either named in a note or blocks. A Halo 2 sound the level names is
//! placed from a map that has the same copy ([`crate::take_sounds`]); one no
//! map has blocks. A string list's words are not carried, which is a note.
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use level_store::key::{Game, split_map_name};
use level_store::{LevelEntry, View};
use tags::repo::{LooseTag, RawRes, TagKey, TagRepo, TagSource};

use crate::edits::{key_text, parse_key};
use crate::reach::{self, Reach};
use crate::take_sounds::{Homes, SND};

/// The sandbox whose systems a Halo 2 map runs.
pub const HALO2_SANDBOX: &str = "halo2";

/// A converted level a take names as its donor.
#[derive(Clone, Debug)]
pub struct Donor {
    pub game: Game,
    /// Its map name (`halo3_guardian`), what a take's `from` holds.
    pub name: String,
    pub entry: LevelEntry,
    /// The game's store revision when it was read (`<tree>/<game>/revision`);
    /// `None` when the store has none.
    pub revision: Option<String>,
}

impl Donor {
    /// The copy of `key` the level reads: its variant, `None` for the main
    /// file.
    pub fn copy(&self, key: &TagKey) -> Option<&str> {
        self.entry.variants.get(key).map(String::as_str)
    }

    /// `halo3_guardian@<revision>`: what a build key names, so a store
    /// converted again builds again.
    pub fn stamp(&self) -> String {
        format!(
            "{}@{}",
            self.name,
            self.revision.as_deref().unwrap_or("none")
        )
    }
}

/// Whether the key is under an imported game's prefix.
pub fn is_converted_key(key: &TagKey) -> bool {
    key.path.split_once('\\').is_some_and(|(dir, _)| Game::from_dir(dir).is_some())
}

/// The converted level `from` names by its map name (`halo3_guardian`,
/// any case); `None` when it names none (a Halo 2 map's name, or a level
/// the store has no entry for). A bare stem is not read: `zanzibar` is
/// Halo 2's map, `halo3_zanzibar` the converted one.
pub fn find(tree: &Path, from: &str) -> Result<Option<Donor>, String> {
    let Some((game, stem)) = split_map_name(from.trim()) else {
        return Ok(None);
    };
    let stem = stem.to_ascii_lowercase();
    let entry = LevelEntry::read_in(game, tree, &stem)
        .map_err(|e| format!("the level entry of {}: {e}", game.map_name(&stem)))?;
    Ok(entry.map(|entry| Donor {
        game,
        name: game.map_name(&entry.stem),
        revision: level_store::read_revision(game, tree),
        entry,
    }))
}

fn copy_text(map: &str, copy: Option<&str>) -> String {
    match copy {
        Some(v) => format!("{map} reads its variant {v}"),
        None => format!("{map} reads the main file"),
    }
}

/// The closure of `key` taken from `donor` into a map that holds `held`
/// (each key with the copy it reads, `None` for the main file): what
/// [`reach::reach`] counts over the level's view, with the blockers and
/// notes of a converted copy (module docs). `map` names the map in them.
pub fn reach(
    tree: &Path,
    donor: &Donor,
    key: &TagKey,
    map: &str,
    held: &BTreeMap<TagKey, Option<String>>,
) -> Result<Reach, String> {
    let mut repo = TagRepo::open(tree).map_err(|e| e.to_string())?;
    let mut view = View::new(&mut repo, &donor.entry.variants);
    let keys: BTreeSet<TagKey> = held.keys().cloned().collect();
    let mut out = reach::reach(&mut view, std::slice::from_ref(key), &keys)?;
    let halo2_sounds = halo2_sounds(&out);
    if !halo2_sounds.is_empty() {
        let homes = Homes::read(tree)?;
        for k in halo2_sounds.iter().filter(|k| homes.of(k, donor.copy(k)).is_none()) {
            out.blockers.push(format!("{}: no Halo 2 map has this sound as {} reads it", key_text(k), donor.name));
        }
    }
    let wordless: Vec<String> = out.added().filter(|t| t.tag.starts_with("unic:")).map(|t| t.tag.clone()).collect();
    if !wordless.is_empty() {
        out.notes.push(format!("the words of {} do not come with it", wordless.join(", ")));
    }
    let mut kept_halo2 = Vec::new();
    for t in out.tags.iter().filter(|t| t.held) {
        let Ok(k) = parse_key(&t.tag) else { continue };
        let theirs = held.get(&k).cloned().flatten();
        let ours = donor.copy(&k);
        if theirs.as_deref() == ours {
            continue;
        }
        let by = t
            .named_by
            .as_ref()
            .map(|n| format!(" (named by {n})"))
            .unwrap_or_default();
        if is_converted_key(&k) {
            out.blockers.push(format!(
                "{}: {map} holds another copy than {} ({}; {}){by}: a map holds one copy of a key",
                t.tag,
                donor.name,
                copy_text(&donor.name, ours),
                copy_text(map, theirs.as_deref()),
            ));
        } else {
            kept_halo2.push(t.tag.clone());
        }
    }
    if !kept_halo2.is_empty() {
        out.notes.push(format!(
            "{} keeps its own Halo 2 {} where {} reads its own variant: {}",
            map,
            if kept_halo2.len() == 1 { "tag" } else { "tags" },
            donor.name,
            kept_halo2.join(", ")
        ));
    }
    if !donor.entry.sandbox.eq_ignore_ascii_case(HALO2_SANDBOX) {
        out.notes.push(format!(
            "{} was converted for the {} sandbox; {map} runs Halo 2's: check it on a game",
            donor.name, donor.entry.sandbox
        ));
    }
    Ok(out)
}

/// The Halo 2 sounds `closure` adds.
fn halo2_sounds(closure: &Reach) -> Vec<TagKey> {
    closure.added().filter_map(|t| parse_key(&t.tag).ok()).filter(|k| k.group == SND && !is_converted_key(k)).collect()
}

/// The tags a take from a converted level adds to a map, as a layer of the
/// build: each read at the copy the level reads, and no other key, so a
/// tag the map holds stays the map's.
pub struct Layer {
    repo: TagRepo,
    variants: BTreeMap<TagKey, String>,
    keys: BTreeSet<TagKey>,
}

impl Layer {
    /// The added tags of `closure`, a [`reach`] from `donor`.
    pub fn new(tree: &Path, donor: &Donor, closure: &Reach) -> Result<Self, String> {
        let keys = closure
            .added()
            .map(|t| parse_key(&t.tag))
            .collect::<Result<BTreeSet<_>, _>>()?;
        Ok(Self {
            repo: TagRepo::open(tree).map_err(|e| e.to_string())?,
            variants: donor
                .entry
                .variants
                .iter()
                .filter(|(k, _)| keys.contains(*k))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
            keys,
        })
    }

    /// Each key the layer gives and the copy it reads.
    pub fn copies(&self) -> impl Iterator<Item = (&TagKey, Option<&str>)> {
        self.keys
            .iter()
            .map(|k| (k, self.variants.get(k).map(String::as_str)))
    }
}

impl TagSource for Layer {
    fn keys(&self) -> Vec<TagKey> {
        self.keys.iter().cloned().collect()
    }

    fn read(&mut self, key: &TagKey) -> tags::repo::Result<Option<LooseTag>> {
        if !self.keys.contains(key) {
            return Ok(None);
        }
        View::new(&mut self.repo, &self.variants).read(key)
    }

    fn raw(&mut self, raw: &RawRes) -> tags::repo::Result<Vec<u8>> {
        self.repo.raw(raw)
    }

    fn groups(&self) -> Vec<map::TagGroup> {
        self.repo.groups()
    }

    fn low_detail_region(
        &mut self,
        key: &TagKey,
    ) -> tags::repo::Result<Option<tags::repo::LowDetail>> {
        if !self.keys.contains(key) {
            return Ok(None);
        }
        View::new(&mut self.repo, &self.variants).low_detail_region(key)
    }
}

/// The build's side of a take of `key` from `from` into a map holding
/// `held`: `None` when `from` is no converted level (a Halo 2 map's take);
/// else the layer of what it adds and the donor's [`Donor::stamp`]. A
/// closure with a blocker is the error, named as the preflight names it.
pub fn take_layer(
    tree: &Path,
    from: &str,
    key: &TagKey,
    map: &str,
    held: &BTreeMap<TagKey, Option<String>>,
) -> Result<Option<(Layer, String)>, String> {
    let Some(donor) = find(tree, from)? else {
        return Ok(None);
    };
    let closure = reach(tree, &donor, key, map, held)?;
    if !closure.blockers.is_empty() {
        return Err(format!(
            "taking {} from {}: {}",
            key_text(key),
            donor.name,
            closure.blockers.join("; ")
        ));
    }
    Ok(Some((Layer::new(tree, &donor, &closure)?, donor.stamp())))
}

#[cfg(test)]
#[path = "donor_tests.rs"]
mod tests;
