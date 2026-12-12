//! Export the shared Elite mesh and its materials by key, including for
//! a multiplayer-only import. Keep only the decoded asset between sources.
use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result, bail};
use h1_assets::models::h1::Node;
use h1_assets::store::Ctx as AssetCtx;
use h1_convert::{elite_arms, shad};
use h1_map::Group;
use h1_store::{LevelKind, Outcome, Source, Store, View, key};
use map::FourCC;
use tags::repo::{TagKey, TagSource};

use super::{Counts, Cx, DiscSource, LEVEL_CONVERTER};

pub(super) struct SharedArms {
    mesh: elite_arms::Arms,
    materials: BTreeMap<TagKey, Option<String>>,
}

impl SharedArms {
    fn export(disc: &mut DiscSource, store: &mut Store, counts: &mut Counts) -> Result<Self> {
        // Disc order is deterministic. Keep a model and its shader from
        // the same source, regardless of which scenario contains them.
        for source in super::disc_sources(&disc.disc)? {
            if source.level != LevelKind::Campaign {
                continue;
            }
            let map = disc.disc.read_map(&mut disc.iso, &source.stem)?;
            if map.find(Group::new(b"bipd"), elite_arms::SOURCE).is_none() {
                continue;
            }
            return Self::from_tags(&map, &source, store, counts)
                .with_context(|| format!("{}: exporting Elite arms", source.stem));
        }
        bail!("missing {}.bipd on the Halo 1 disc", elite_arms::SOURCE)
    }

    fn from_tags(
        map: &h1_map::H1Map,
        source: &Source,
        store: &mut Store,
        counts: &mut Counts,
    ) -> Result<Self> {
        let mesh = elite_arms::extract(map).map_err(anyhow::Error::msg)?;
        let mut ctx = AssetCtx { map, source, store };
        let shader = map
            .find(Group::new(b"soso"), elite_arms::ARM_SHADER)
            .context("missing Elite arm model shader")?;
        let definition = shad::read_h1(map, shader).context("cannot read the Elite arm shader")?;
        let (bindings, _) = shad::bindings(map, shader, &definition);
        let shader_key = ctx.key(shader, b"shad")?;
        let mut outputs = shad::to_store(&mut ctx, shader, &shad::StoreTemplates::default())?;
        // The shader converter writes derived images. Plain bindings use
        // the bitmap converter, just as they do during the asset pass.
        let mut bitmaps = BTreeSet::new();
        for binding in bindings {
            if binding.derive == shad::Derive::Plain && bitmaps.insert(binding.map.bitmap.0) {
                let bitmap = map.tag(binding.map.bitmap)?;
                outputs.push(h1_assets::bitmaps::store::to_store(&mut ctx, bitmap)?);
            }
        }
        let mut materials = BTreeMap::new();
        for stored in outputs {
            counts.add(&stored.outcome);
            materials.insert(stored.key, variant(stored.outcome)?);
        }
        if !materials.contains_key(&shader_key) {
            bail!("conversion produced no arm shader at {shader_key}");
        }
        Ok(Self { mesh, materials })
    }
}

/// A generated model or explicitly borrowed disc material has a selected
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
    pub(super) fn elite_hands(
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
            reuse_disc_rig(self.store, &nodes, variants)?;
            counts.reused += 1;
            return Ok(());
        };
        if self.shared_arms.is_none() {
            *self.shared_arms = Some(SharedArms::export(disc, self.store, counts)?);
        }
        let arms = self.shared_arms.as_ref().expect("opened above");
        let built = elite_arms::build(&arms.mesh, &nodes).map_err(anyhow::Error::msg)?;
        let out = self
            .store
            .put_generated_built(self.source, LEVEL_CONVERTER, &built)?;
        counts.add(&out);
        select(variants, &built.tag.key, variant(out)?.as_ref());
        for (k, v) in &arms.materials {
            select(variants, k, v.as_ref());
        }
        Ok(())
    }
}

/// A subsequent PC-only import can use a previously built rig and its
/// selected materials when its cyborg has the identical bind pose.
fn reuse_disc_rig(
    store: &mut Store,
    nodes: &[Node],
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
        let closure = tags::repo::closure(&mut view, std::slice::from_ref(&key))?;
        if !closure.missing.is_empty() {
            bail!(
                "stored Elite arm material closure is incomplete: {:?}",
                closure.missing
            );
        }
        for tag in closure
            .tags
            .iter()
            .filter(|t| key::Game::Halo1.owns(&t.key))
        {
            select(variants, &tag.key, files.get(&tag.key));
        }
        return Ok(());
    }
    bail!("supply halo1.iso to fit the retail Elite to this first-person skeleton")
}
