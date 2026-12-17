//! Stage two of the kit: character classes, the ships and the drop pod
//! taken from the tag repository into the kit map.
//!
//! A class is a `char` tag, by its path, and everything it references that
//! the base lacks, added by `tag_repo_build::build::add_closure`, with its
//! sounds' entries merged into the base's `ugh!` gestalt
//! (`tag_writers::sounds::repo::RepoSounds`). A tag the base already has
//! (same group and path) is reused, so a class costs only what the base and
//! the classes before it lack.
//!
//! The repository is the tag tree `h2 tags extract` makes (`<data>/tags`).
//! A *donor* is a retail map's name: the tree is read as that map had it
//! (`TagRepo::for_map`), so a sound's indices and its gestalt are the same
//! map's. A tag comes from the first donor whose manifest lists it. A donor
//! or tag the tree lacks is a named error; nothing falls back to a map on
//! the disc.
//!
//! Each class costs tag memory, and a multiplayer map has little
//! headroom. The class list is in keep order: the first class is the
//! last to go. The builder (`crate::build_with_classes`) either refuses a
//! build that does not fit and reports every class's cost, or, with
//! [`Classes::cut_to_fit`], drops classes from the end of the list until
//! it fits and reports what it cut. The palette rows follow the list, one
//! after the authored Elite.
use std::collections::HashSet;
use std::path::Path;

use anyhow::{Context, Result, anyhow};
use firefight::Faction;
use tag_writers::sounds::{gestalt, repo::RepoSounds};
use map::{
    FourCC, TagId,
    build::{TagPayload, TagSet},
};
use serde::Serialize;
use tags::repo::{self, TagKey, TagRepo, TagSource};
use tag_repo_build::build::add_closure;

const VEHI: FourCC = FourCC(*b"vehi");
/// A tag index entry.
const INDEX_ENTRY: usize = 16;

/// One class: the `char` tag at `path` in donor number `donor`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClassSpec {
    /// The class's name in costs and errors.
    pub name: String,
    /// Index into [`Classes::donors`].
    pub donor: usize,
    /// The `char` tag's path in the tree.
    pub path: String,
    /// Who the class fights for: the kit writes it with the palette row
    /// (`ai::class_squads`) and the game places the class's squads on that
    /// faction's team.
    pub faction: Faction,
}

/// The classes a kit build brings in.
#[derive(Clone, Debug)]
pub struct Classes<'a> {
    /// The tag tree the tags are read from (`<data>/tags`).
    pub tree: &'a Path,
    /// The retail maps the tree is read as, in preference order: a ship
    /// or pod comes from the first that holds it, a class from its own.
    pub donors: Vec<&'a str>,
    /// Keep order: the last class is the first cut.
    pub specs: Vec<ClassSpec>,
    /// Drop classes from the end until the build fits, instead of
    /// refusing it.
    pub cut_to_fit: bool,
}

impl Classes<'_> {
    /// The size the ship `path` gives, from the first donor that holds it
    /// ([`crate::ship::dims_in_tree`]).
    pub(crate) fn ship_dims(&self, path: &str) -> Option<crate::ship::Dims> {
        let key = TagKey::new(VEHI, path);
        self.donors.iter().find_map(|d| {
            let mut view = View::open(self.tree, d).ok()?;
            view.held
                .contains(&key)
                .then(|| crate::ship::dims_in_tree(&mut view.repo, path))
                .flatten()
        })
    }
}

/// What one class added to the kit map.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ClassCost {
    pub name: String,
    /// Tags copied in (those the map already had are not counted).
    pub tags: usize,
    /// `snd!` tags whose gestalt entries came along.
    pub sounds: usize,
    /// Tag memory of the copied tags and their index entries, without
    /// alignment and without the gestalt's growth. The build's tag growth
    /// is the exact total.
    pub bytes: usize,
    /// Local raw resources copied (file bytes, not tag memory).
    pub raw: u64,
}

/// A donor's view of the tree: its tags as that map had them.
struct View {
    donor: String,
    repo: TagRepo,
    /// The tags the map's manifest lists.
    held: HashSet<TagKey>,
    /// The map's sound gestalt.
    ugh: Option<TagKey>,
}

impl View {
    fn open(tree: &Path, donor: &str) -> Result<Self> {
        let named = |e: tags::repo::Error| {
            anyhow!("donor {donor}: the tag tree {}: {e}", tree.display())
        };
        let manifest = TagRepo::open(tree).map_err(named)?.manifest(donor).map_err(named)?;
        let repo = TagRepo::for_map(tree, donor).map_err(named)?;
        let ugh = manifest
            .tags
            .iter()
            .map(|(k, _)| k)
            .find(|k| k.group == gestalt::UGH)
            .cloned();
        Ok(View {
            donor: donor.to_owned(),
            repo,
            held: manifest.tags.into_iter().map(|(k, _)| k).collect(),
            ugh,
        })
    }
}

impl TagSource for View {
    fn keys(&self) -> Vec<TagKey> {
        self.repo.keys()
    }

    fn read(&mut self, key: &TagKey) -> repo::Result<Option<repo::LooseTag>> {
        let tag = self.repo.read(key)?;
        // Outskirts shares one obstacle effect between Marines and Grunts.
        // The closure writer needs a tree under each referenced name. Only
        // materialize a whole same-format effect from this exact donor.
        if key.group == FourCC(*b"jpt!")
            && let Some(repo::Body::Alias { owner, offset: 0 }) = tag.as_ref().map(|t| &t.body)
            && owner.group == key.group
            && self.held.contains(key)
            && self.held.contains(owner)
            && let Some(repo::LooseTag { body: repo::Body::Tree(tree), .. }) = self.repo.read(owner)?
        {
            return Ok(Some(repo::LooseTag {
                key: key.clone(),
                body: repo::Body::Tree(tree),
            }));
        }
        // An older extraction can omit an animation's static poses
        // when a packed quaternion looks like a pointer. Read the
        // graph again under the current schema from this same donor's
        // stored map. Never accept a partial graph or edit the store.
        if key.group == FourCC(*b"jmad")
            && let Some(repo::Body::Tree(graph)) = tag.as_ref().map(|t| &t.body)
            && !graph.losses.is_empty()
            && self.held.contains(key)
            && self.repo.has_skeleton(&self.donor)
        {
            let map = map::Map::from_reader(self.repo.store_file(&self.donor)?)?;
            let mut shared = tag_repo_build::SharedFiles::default();
            let schema = tags::schema::Schema::builtin();
            let mut src = tag_repo_build::MapSource::new(schema, map, &mut shared)?;
            return src.read(key);
        }
        Ok(tag)
    }

    fn raw(&mut self, raw: &repo::RawRes) -> repo::Result<Vec<u8>> {
        self.repo.raw(raw)
    }

    fn groups(&self) -> Vec<map::TagGroup> {
        self.repo.groups()
    }

    fn low_detail_region(&mut self, key: &TagKey) -> repo::Result<Option<repo::LowDetail>> {
        self.repo.low_detail_region(key)
    }
}

/// The classes, and the dropship when asked for, added to a set.
#[derive(Default)]
pub(crate) struct Copied {
    /// The `char` tags, in palette order.
    pub ids: Vec<TagId>,
    /// Each class's faction, in palette order.
    pub factions: Vec<Faction>,
    pub costs: Vec<ClassCost>,
    /// The ships' `vehi` tags and what each added, in the order asked.
    pub ships: Vec<(TagId, ClassCost)>,
    /// The drop pod's `vehi` tag and what it added.
    pub pod: Option<(TagId, ClassCost)>,
    pub supply: Option<ClassCost>,
    pub beam: Option<TagId>,
    pub equipment_bytes: usize,
}

/// Donors opened once, and the sounds merged into the base's gestalt
/// once, shared by every copy of a build.
struct Copier<'a, 'b> {
    tree: &'a Path,
    donors: &'b [&'a str],
    views: Vec<Option<View>>,
    sounds: RepoSounds,
}

impl<'a, 'b> Copier<'a, 'b> {
    fn new(tree: &'a Path, donors: &'b [&'a str]) -> Self {
        Copier {
            tree,
            donors,
            views: donors.iter().map(|_| None).collect(),
            sounds: RepoSounds::default(),
        }
    }

    fn open(&mut self, donor: usize) -> Result<()> {
        if self.views[donor].is_none() {
            self.views[donor] = Some(View::open(self.tree, self.donors[donor])?);
        }
        Ok(())
    }

    /// The first donor whose map held the tag `path` of `group`.
    fn donor_of(&mut self, group: FourCC, path: &str) -> Result<Option<usize>> {
        let key = TagKey::new(group, path);
        for i in 0..self.donors.len() {
            self.open(i)?;
            if self.views[i].as_ref().is_some_and(|v| v.held.contains(&key)) {
                return Ok(Some(i));
            }
        }
        Ok(None)
    }

    /// Copy the `group` tag `path` of donor `donor`, and what it
    /// references, into `set`.
    fn copy(
        &mut self,
        set: &mut TagSet,
        name: &str,
        donor: usize,
        group: FourCC,
        path: &str,
    ) -> Result<(TagId, ClassCost)> {
        let donor_name = *self
            .donors
            .get(donor)
            .with_context(|| format!("class {name}: no donor number {donor}"))?;
        self.open(donor)
            .map_err(|e| anyhow!("class {name}: {e}"))?;
        let view = self.views[donor].as_mut().expect("opened above");
        let key = TagKey::new(group, path);
        if !view.held.contains(&key) {
            return Err(anyhow!("class {name}: donor {donor_name} has no {group} {path}"));
        }
        match &view.ugh {
            Some(ugh) => self.sounds.from_donor(donor_name, ugh.clone()),
            None => self.sounds.no_donor(),
        }
        let before = self.sounds.raw;
        let added = add_closure(
            set,
            view,
            std::slice::from_ref(&key),
            Some(&mut self.sounds),
        )
        .map_err(|e| anyhow!("class {name}: donor {donor_name}: {e}"))?;
        let mut bytes = 0;
        for k in &added.keys {
            bytes += INDEX_ENTRY;
            if let Some(id) = set.find(k.group, &k.path)
                && let Some(TagPayload::Built(block)) = set.tag(id).map(|t| &t.payload)
            {
                bytes += block.tree_len() as usize;
            }
        }
        Ok((
            added.roots[0],
            ClassCost {
                name: name.to_owned(),
                tags: added.keys.len(),
                sounds: added.sounds,
                bytes,
                raw: added.raw.1 + (self.sounds.raw.1 - before.1),
            },
        ))
    }

    /// Install the merged gestalt, when a copy brought sounds.
    fn finish(&mut self, set: &mut TagSet) -> Result<()> {
        self.sounds
            .finish(set)
            .map_err(|e| anyhow!("sound gestalt: {e}"))
    }
}

/// Copy the first `keep` classes of `all` into `set`, in order, then the
/// `ships` (`vehi` tags' paths, each from the first donor that has it)
/// when asked: a ship the donors cannot give, or the tree cannot add, is
/// a [`ShipRefused`]; then the drop `pod` the same way ([`PodRefused`]).
/// Nothing is undone on an error: the caller drops the set.
pub(crate) fn add(
    set: &mut TagSet,
    all: &Classes<'_>,
    keep: usize,
    ships: &[&str],
    pod: Option<&str>,
    supply: bool,
    equipment: &[crate::open::Equipment],
) -> Result<Copied> {
    let mut donors = all.donors.clone();
    if supply {
        donors.push(crate::open::SUPPLY_DONOR);
    }
    for group in equipment {
        if !donors.contains(&group.donor) {
            donors.push(group.donor);
        }
    }
    let mut copier = Copier::new(all.tree, &donors);
    let mut out = Copied::default();
    for spec in &all.specs[..keep.min(all.specs.len())] {
        let (id, cost) = copier.copy(set, &spec.name, spec.donor, CHAR, &spec.path)?;
        out.ids.push(id);
        out.factions.push(spec.faction);
        out.costs.push(cost);
    }
    for (n, path) in ships.iter().enumerate() {
        // The Phantom is the first of the ships; a later one is optional.
        let (what, refuse): (&str, fn(String) -> anyhow::Error) = if n == 0 {
            ("dropship", |m| ShipRefused(m).into())
        } else {
            ("pelican", |m| PelicanRefused(m).into())
        };
        let refused = |e: anyhow::Error| refuse(format!("{what}: {e:#}"));
        let donor = copier
            .donor_of(VEHI, path)
            .map_err(refused)?
            .ok_or_else(|| {
                refuse(format!(
                    "no donor map's tags carry the {what} {path} ({} donors)",
                    all.donors.len()
                ))
            })?;
        out.ships.push(copier.copy(set, what, donor, VEHI, path).map_err(refused)?);
    }
    if let Some(path) = pod {
        let refused = |e: anyhow::Error| anyhow::Error::from(PodRefused(format!("drop pod: {e:#}")));
        let donor = copier
            .donor_of(VEHI, path)
            .map_err(refused)?
            .ok_or_else(|| {
                PodRefused(format!(
                    "no donor map's tags carry the drop pod {path} ({} donors)",
                    all.donors.len()
                ))
            })?;
        out.pod = Some(copier.copy(set, "pod", donor, VEHI, path).map_err(refused)?);
    }
    if supply {
        let (_, cost) = copier
            .copy(set, "supply", all.donors.len(), FourCC(*b"bloc"), crate::open::SUPPLY_CRATE)
            .map_err(|e| PodRefused(format!("Incursion supply crate: {e:#}")))?;
        out.supply = Some(cost);
    }
    // Keep sound indices in the same donor session as the campaign classes.
    // A failed group discards the entire in-progress TagSet in fit_within.
    for group in equipment {
        let donor = donors.iter().position(|d| *d == group.donor).expect("equipment donor added");
        for &(kind, path) in group.roots {
            let (id, cost) = copier.copy(set, group.name, donor, kind, path)
                .map_err(|e| crate::open::equipment::Omitted(group.name, format!("{e:#}")))?;
            if group.name == "shadow" {
                crate::open::equipment::cargo_variant(set, id)
                    .map_err(|e| crate::open::equipment::Omitted(group.name, format!("{e:#}")))?;
            }
            if kind == CHAR {
                out.ids.push(id);
                out.factions.push(Faction::Covenant);
                out.costs.push(cost);
            } else {
                if path == crate::open::equipment::BEAM {
                    out.beam = Some(id);
                }
                out.equipment_bytes += cost.bytes;
            }
        }
    }
    copier.finish(set)?;
    Ok(out)
}

/// One unit tag (`bipd` or `vehi`) at `path` and what it references added
/// to `set` from the first of `donors` whose map held it, its sounds merged
/// into the set's gestalt, as a class is: the Forge kit's bodies
/// (`forge_build`'s `bodies`). `name` names it in errors. Nothing is undone
/// on an error: the caller copies into a clone and drops it.
pub fn copy_unit(
    set: &mut TagSet,
    tree: &Path,
    donors: &[&str],
    name: &str,
    group: FourCC,
    path: &str,
) -> Result<(TagId, ClassCost)> {
    let mut copier = Copier::new(tree, donors);
    let donor = copier.donor_of(group, path)?.ok_or_else(|| {
        anyhow!("no donor map's tags carry {group} {path} ({})", donors.join(", "))
    })?;
    let copied = copier.copy(set, name, donor, group, path)?;
    copier.finish(set)?;
    Ok(copied)
}

const CHAR: FourCC = FourCC(*b"char");

/// The dropship cannot be copied in: no donor has it, or a donor's copy
/// is refused. A caller on `auto` builds without the ship; one that asked
/// for it fails with the reason.
#[derive(Debug)]
pub(crate) struct ShipRefused(pub String);

impl std::fmt::Display for ShipRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ShipRefused {}

/// The Pelican cannot be copied in. The build goes without it, and says why.
#[derive(Debug)]
pub(crate) struct PelicanRefused(pub String);

impl std::fmt::Display for PelicanRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for PelicanRefused {}

/// The drop pod cannot be copied in: no donor has it, or a donor's copy is
/// refused. The build goes without pods, and says why.
#[derive(Debug)]
pub(crate) struct PodRefused(pub String);

impl std::fmt::Display for PodRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for PodRefused {}

/// A build over the tag headroom, in the stage-one kit's words: a caller
/// tells it from any other error and cuts a class.
#[derive(Debug)]
pub(crate) struct Overflow(pub String);

impl std::fmt::Display for Overflow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Overflow {}

/// The classes' costs for an error message, the last in the cut order last.
pub(crate) fn describe(costs: &[ClassCost]) -> String {
    if costs.is_empty() {
        return String::new();
    }
    let list: Vec<_> = costs
        .iter()
        .map(|c| format!("{} {} B ({} tags)", c.name, c.bytes, c.tags))
        .collect();
    format!(
        "; classes in keep order, the last cut first: {}",
        list.join(", ")
    )
}

#[cfg(test)]
mod tests;
