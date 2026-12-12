//! One campaign Elite for multiplayer. Store the biped's loose dependencies
//! once, then fit its arms to each multiplayer map's cyborg skeleton.
use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result, bail};
use h1_assets::models::h1::Node;
use h1_assets::store::Ctx as AssetCtx;
use h1_convert::elite_arms;
use h1_convert::store::{Env, h2_group};
use h1_map::Group;
use h1_store::{LevelKind, Outcome, Source, Store, View, key};
use map::FourCC;
use tags::repo::{LooseTag, TagKey, TagSource};

use super::{Bases, Counts, Cx, DiscSource, LEVEL_CONVERTER, StoreTemplates};

pub(super) struct SharedElite {
    mesh: elite_arms::Arms,
    keys: BTreeSet<TagKey>,
    variants: BTreeMap<TagKey, String>,
}

impl SharedElite {
    fn export(
        disc: &mut DiscSource,
        bases: &mut Bases,
        store: &mut Store,
        counts: &mut Counts,
    ) -> Result<Self> {
        // Disc order is deterministic. The donor is never entered as a level.
        for source in super::disc_sources(&disc.disc)? {
            if source.level != LevelKind::Campaign {
                continue;
            }
            let map = disc.disc.read_map(&mut disc.iso, &source.stem)?;
            if map.find(Group::new(b"bipd"), elite_arms::SOURCE).is_none() {
                continue;
            }
            return Self::from_tags(&map, &source, bases, store, counts)
                .with_context(|| format!("{}: exporting the Elite biped and arms", source.stem));
        }
        bail!("missing {}.bipd on the Halo 1 disc", elite_arms::SOURCE)
    }

    fn from_tags(
        map: &h1_map::H1Map,
        source: &Source,
        bases: &mut Bases,
        store: &mut Store,
        counts: &mut Counts,
    ) -> Result<Self> {
        let mesh = elite_arms::extract(map).map_err(anyhow::Error::msg)?;
        let mode = bases.mode(source.level)?;
        let objects = h1_objects::to_store::to_store(
            map,
            &mode.base,
            &mut h1_objects::to_store::RepoTemplates(&mut mode.repo),
            store,
            source,
            &[(*b"bipd", elite_arms::SOURCE.to_owned())],
        )?;
        let mut produced = BTreeSet::new();
        let mut variants = objects.variants;
        for (k, out) in objects.tags {
            counts.add(&out);
            produced.insert(k);
        }

        // Follow the converted references. A model names shaders, shaders
        // supply derived images, and a graph can name further sounds. Never
        // satisfy a missing donor output with an unrelated store's main file.
        let mut ctx = AssetCtx { map, source, store };
        let mut env = Env::new(&ctx, StoreTemplates::default())?;
        env.model_rounds = h1_objects::convert::weapon_model_rounds(map).0;
        let keys = elite_closure(&[body_key()?], |k| {
            if !produced.contains(k) {
                let path = key::source_path(k).context("expected a Halo 1 dependency")?;
                let mut matching = map.tags().iter().filter(|t| {
                    t.name.eq_ignore_ascii_case(path) && h2_group(t.group) == Some(k.group.0)
                });
                let tag = matching
                    .next()
                    .with_context(|| format!("no donor asset for {k}"))?;
                if matching.next().is_some() {
                    bail!("multiple donor assets for {k}");
                }
                for stored in h1_convert::store::to_store(&mut ctx, tag, &env)? {
                    counts.add(&stored.outcome);
                    select(
                        &mut variants,
                        &stored.key,
                        variant(stored.outcome)?.as_ref(),
                    );
                    produced.insert(stored.key);
                }
                if !produced.contains(k) {
                    bail!("donor conversion produced no {k}");
                }
            }
            View::new(ctx.store.repo(), &variants)
                .read(k)?
                .with_context(|| format!("missing converted Elite dependency {k}"))
        })?;
        Ok(Self {
            mesh,
            keys,
            variants,
        })
    }
}

fn body_key() -> Result<TagKey> {
    Ok(key::key(FourCC(*b"bipd"), elite_arms::SOURCE)?)
}

/// Only walk Halo 1 dependencies. The build resolves Halo 2 templates.
fn elite_closure(
    roots: &[TagKey],
    mut read: impl FnMut(&TagKey) -> Result<LooseTag>,
) -> Result<BTreeSet<TagKey>> {
    let mut seen = BTreeSet::new();
    let mut todo = roots.to_vec();
    while let Some(k) = todo.pop() {
        if !key::is_halo1(&k) || !seen.insert(k.clone()) {
            continue;
        }
        if h1_store::level_own(&k) {
            bail!("Elite dependency {k} belongs to a level");
        }
        let tag = read(&k)?;
        if h1_store::PAYLOAD_GROUPS.contains(&k.group) && h1_store::payload_of(&tag).is_none() {
            bail!("Elite dependency {k} has no payload");
        }
        todo.extend(tag.references());
    }
    Ok(seen)
}

/// The biped also names shared objects and effects. Keep the multiplayer
/// map's own copies of those, including when it selected the main file.
fn select_elite(
    variants: &mut BTreeMap<TagKey, String>,
    map_keys: &BTreeSet<TagKey>,
    keys: &BTreeSet<TagKey>,
    files: &BTreeMap<TagKey, String>,
) {
    for k in keys {
        if !map_keys.contains(k) || k.path.starts_with(r"halo1\characters\elite\") {
            select(variants, k, files.get(k));
        }
    }
}

/// A generated model or explicitly borrowed disc asset has a selected
/// file even when it is the main file and a PC level selected a variant.
fn select(variants: &mut BTreeMap<TagKey, String>, key: &TagKey, file: Option<&String>) {
    if let Some(v) = file {
        variants.insert(key.clone(), v.clone());
    } else {
        variants.remove(key);
    }
}

fn variant(outcome: Outcome) -> Result<Option<String>> {
    match outcome {
        Outcome::New => Ok(None),
        Outcome::Reused { variant } => Ok(variant),
        Outcome::Variant(v) => Ok(Some(v)),
        Outcome::DiscWins => bail!("expected a specific disc asset, got an unspecified disc copy"),
    }
}

impl Cx<'_> {
    pub(super) fn elite_player(
        &mut self,
        counts: &mut Counts,
        variants: &mut BTreeMap<TagKey, String>,
    ) -> Result<()> {
        let cyborg = key::key(FourCC(*b"mode"), r"characters\cyborg\fp\fp")?;
        if self.store.is_errored_in(&self.source.stem, &cyborg) {
            bail!("the conversion of {cyborg} failed");
        }
        let target = View::new(self.store.repo(), variants)
            .read(&cyborg)?
            .with_context(|| format!("missing converted hands model {cyborg}"))?;
        let nodes = elite_arms::target::read(&target).map_err(anyhow::Error::msg)?;
        let Some(disc) = self.disc.as_deref_mut() else {
            reuse_disc_rig(self.store, &nodes, &self.asset_keys, variants)?;
            counts.reused += 1;
            return Ok(());
        };
        if self.shared_elite.is_none() {
            *self.shared_elite = Some(SharedElite::export(disc, self.bases, self.store, counts)?);
        }
        let elite = self.shared_elite.as_ref().expect("opened above");
        let built = elite_arms::build(&elite.mesh, &nodes).map_err(anyhow::Error::msg)?;
        let out = self
            .store
            .put_generated_built(self.source, LEVEL_CONVERTER, &built)?;
        counts.add(&out);
        select(variants, &built.tag.key, variant(out)?.as_ref());
        select_elite(variants, &self.asset_keys, &elite.keys, &elite.variants);
        Ok(())
    }
}

/// A subsequent PC-only import can use a stored Elite when its cyborg has
/// the identical bind pose and both the biped and arms are complete.
fn reuse_disc_rig(
    store: &mut Store,
    nodes: &[Node],
    map_keys: &BTreeSet<TagKey>,
    variants: &mut BTreeMap<TagKey, String>,
) -> Result<()> {
    let key = key::key(FourCC(*b"mode"), elite_arms::NAME)?;
    let copies = store.entries(&key).to_vec();
    for copy in copies.iter().filter(|e| e.converter == LEVEL_CONVERTER) {
        let Some(level) = store.level(&copy.map) else {
            continue;
        };
        let mut files = level.variants.clone();
        select(&mut files, &key, copy.variant.as_ref());
        let mut view = View::new(store.repo(), &files);
        let Some(tag) = view.read(&key)? else {
            continue;
        };
        if elite_arms::target::read(&tag).map_err(anyhow::Error::msg)? != nodes {
            continue;
        }
        let keys = elite_closure(&[key.clone(), body_key()?], |k| {
            view.read(k)?
                .with_context(|| format!("missing stored Elite dependency {k}: supply halo1.iso"))
        })?;
        select_elite(variants, map_keys, &keys, &files);
        return Ok(());
    }
    bail!("supply halo1.iso to import the Elite and fit its arms to this first-person skeleton")
}

#[cfg(test)]
#[path = "elite_hands_tests.rs"]
mod tests;
