//! A built-in multiplayer variant authors its extra squads on the assembled
//! map. Bring their body into the loose tag closure before building the base,
//! so its dependencies and format table use the same datums as every other
//! tag. The recipe must preserve those datums when appending its own tags.

use std::io::Cursor;

use map::build::ResourceBuild;
use tags::repo::skeleton::{Extents, Skeleton};
use vfs::store_map::LevelImage;

use super::*;
use crate::sandbox::{CharRow, Sandbox};

type Build<'a> = dyn FnOnce(&[u8], &str) -> Result<Vec<u8>, String> + 'a;

pub(super) struct Recipe<'a> {
    pub key: &'a str,
    pub alias: &'a str,
    build: Box<Build<'a>>,
}

pub(super) struct Bound<'a> {
    pub unit: TagKey,
    recipe: Recipe<'a>,
}

impl SandboxLevels {
    /// Independent cache warmer with the same package policy. Only the game
    /// opening the resulting image should record its HUD and tag formats.
    pub fn variant_worker(&self) -> Self {
        Self {
            strict: self.strict.clone(),
            ..Self::new(
                self.store.clone(),
                self.images.clone(),
                self.sandboxes.clone(),
                Arc::clone(&self.packages),
            )
        }
    }

    /// `variant` identifies the recipe, including its package ID and map alias.
    pub fn variant_id(
        &mut self,
        base: &str,
        sandbox: &str,
        variant: &str,
    ) -> Result<String, String> {
        let level = level_ref(&self.store, base)?;
        if level.cache_type != CacheType::Multiplayer {
            return Err(err(base, "a multiplayer variant needs a multiplayer base"));
        }
        let target = target_of(sandbox, &level, &self.sandboxes)?;
        let inputs = built_inputs_with(
            &self.store,
            &self.sandboxes,
            &level,
            &target,
            &mut self.hashes,
        )?;
        Ok(image_id(&level, inputs, &self.packages, Some(variant)).to_string())
    }

    /// Open a cached multiplayer variant, or build it from the assembled map
    /// and the selected Elite's unit path. Pass the exact same recipe key
    /// (including `alias`) to [Self::variant_id].
    pub fn variant_image(
        &mut self,
        base: &str,
        sandbox: &str,
        variant: &str,
        alias: &str,
        build: impl FnOnce(&[u8], &str) -> Result<Vec<u8>, String>,
    ) -> Result<LevelImage, String> {
        if alias.is_empty() || alias.len() >= 32 || !alias.is_ascii() || alias.contains('\0') {
            return Err(err(base, "invalid multiplayer variant map alias"));
        }
        let req = Request {
            store: &self.store,
            images: &self.images,
            level: base,
            sandbox,
            sandboxes: &self.sandboxes,
            packages: &self.packages,
        };
        let recipe = Recipe {
            key: variant,
            alias,
            build: Box::new(build),
        };
        let a = assemble_with(&req, &self.strict, &mut self.hashes, Some(recipe))?;
        self.report(alias, &a);
        Self::image_of(a).ok_or_else(|| err(base, "multiplayer variant has no image"))
    }
}

impl<'a> Recipe<'a> {
    pub(super) fn bind(self, level: &LevelRef, target: &Sandbox) -> Result<Bound<'a>, String> {
        if level.cache_type != CacheType::Multiplayer {
            return Err(err(
                &level.stem,
                "a multiplayer variant needs a multiplayer base",
            ));
        }
        let Some(CharRow::Pair { biped, .. }) = target.char_row("elite") else {
            return Err(build_error(
                level,
                &target.id,
                "missing Elite unit for multiplayer variant",
            ));
        };
        Ok(Bound {
            unit: biped.clone(),
            recipe: self,
        })
    }
}

impl Bound<'_> {
    pub(super) fn image(
        self,
        resources: ResourceBuild,
        patch: Option<resources::Patch>,
        raw_root: &Path,
    ) -> Result<(Skeleton, Extents), String> {
        // The kit builder consumes a complete map. Keep normal level builds
        // streaming, and reuse the raw ranges preserved by the pinned writer.
        let mut raw = Vec::new();
        let mut base = Vec::with_capacity(resources.layout.file_size as usize);
        for part in resources.parts() {
            if part.raw {
                raw.push((part.offset, part.bytes.len() as u64));
            }
            base.extend_from_slice(part.bytes);
        }
        drop(resources);
        if let Some(patch) = patch {
            raw.extend(patch.raw);
            base = patch.overlay.materialise(base);
        }
        let mut bytes = (self.recipe.build)(&base, &self.unit.path)?;
        validate_tags(&base, &bytes)?;
        drop(base);
        // Same header field as vfs::ContentMap's alias, outside the checksum.
        let name = &mut bytes[0x198..0x198 + 32];
        name.fill(0);
        name[..self.recipe.alias.len()].copy_from_slice(self.recipe.alias.as_bytes());
        vfs::raw_store::keep_all(raw_root, |put| {
            crate::level::split(&bytes, &Extents::default(), &raw, &mut |b| put(b.into()))
        })
    }
}

fn validate_tags(base: &[u8], bytes: &[u8]) -> Result<(), String> {
    let before = map::Map::from_reader(Cursor::new(base)).map_err(|e| e.to_string())?;
    let after = map::Map::from_reader(Cursor::new(bytes)).map_err(|e| e.to_string())?;
    if after.header().cache_type != CacheType::Multiplayer
        || after.tags().len() < before.tags().len()
        || before
            .tags()
            .iter()
            .zip(after.tags())
            .any(|(a, b)| a.id != b.id || a.group != b.group || a.name != b.name)
    {
        return Err("multiplayer variant changed the base map's tag identities".into());
    }
    Ok(())
}
