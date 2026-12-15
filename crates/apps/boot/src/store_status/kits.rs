//! Built-in Firefight packages stay mounted below the level backend.
//! Only a different AI cast needs a fresh image. The patch was made for
//! the unmodified disc file and cannot be applied to a rebuilt tag index.
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use vfs::level_map::{BuildJob, LevelBuilds, Mix, NATIVE, SharedBuilds};
use vfs::store_map::LevelImage;
use workspace::level_sandbox::SandboxLevels;

pub(super) fn shared(levels: SandboxLevels, store: PathBuf) -> SharedBuilds {
    SharedBuilds(Arc::new(Mutex::new(KitLevels { levels, store })))
}

struct KitLevels {
    levels: SandboxLevels,
    store: PathBuf,
}

struct Kit<'a> {
    base: &'a str,
    alias: &'a str,
    key: &'a str,
}

impl<'a> Kit<'a> {
    /// See game_core::new_maps::kit_level. The full package ID includes the
    /// layout and kit version. An alias change also changes the cache header.
    fn parse(key: &'a str) -> Option<Self> {
        let mut fields = key.strip_prefix("firefight/")?.split('/');
        let (base, alias, id) = (fields.next()?, fields.next()?, fields.next()?);
        if fields.next().is_some()
            || alias.is_empty()
            || id.is_empty()
            || !firefight_kit::builtin::MAPS.contains(&base)
        {
            return None;
        }
        Some(Self { base, alias, key })
    }

    fn build(
        &self,
        levels: &mut SandboxLevels,
        store: &Path,
        mix: &str,
    ) -> Result<LevelImage, String> {
        levels.variant_image(self.base, mix, self.key, self.alias, |base, unit| {
            firefight_kit::build_builtin_with_unit(base, self.base, store, unit)
                .map_err(|e| format!("Firefight on {} with {unit}: {e:#}", self.base))
        })
    }
}

/// Built-in kit layouts rely on the base map's own item palette, player
/// units and physics. Only select the character unit for the kit author.
fn kit_mix(sandbox: &str) -> Result<Option<String>, String> {
    let cast = Mix::parse(sandbox)?.for_multiplayer().characters;
    if matches!(cast.as_str(), NATIVE | "halo2") {
        return Ok(None);
    }
    let mut mix = Mix::uniform(NATIVE);
    mix.multiplayer_characters = Some(cast);
    Ok(Some(mix.id()))
}

impl LevelBuilds for KitLevels {
    fn id(&mut self, level: &str, sandbox: &str) -> Result<Option<String>, String> {
        let Some(kit) = Kit::parse(level) else {
            return self.levels.id(level, sandbox);
        };
        kit_mix(sandbox)?
            .map(|mix| self.levels.variant_id(kit.base, &mix, kit.key))
            .transpose()
    }

    fn image(&mut self, level: &str, sandbox: &str) -> Result<Option<LevelImage>, String> {
        let Some(kit) = Kit::parse(level) else {
            return self.levels.image(level, sandbox);
        };
        let Some(mix) = kit_mix(sandbox)? else {
            game::sandbox::record(kit.alias, None);
            return Ok(None);
        };
        kit.build(&mut self.levels, &self.store, &mix).map(Some)
    }

    fn build_job(&mut self, level: &str, sandbox: &str) -> Result<Option<BuildJob>, String> {
        if Kit::parse(level).is_none() {
            return self.levels.build_job(level, sandbox);
        }
        let Some(mix) = kit_mix(sandbox)? else {
            return Ok(None);
        };
        let mut worker = self.levels.variant_worker();
        let store = self.store.clone();
        let level = level.to_owned();
        Ok(Some(Box::new(move || {
            Kit::parse(&level)
                .expect("checked kit")
                .build(&mut worker, &store, &mix)
                .map(|_| ())
        })))
    }

    /// The store's levels' image jobs; a kit level is built and given
    /// under the lock, as [`Self::image`] does.
    fn image_job(&mut self, level: &str, sandbox: &str) -> Result<Option<vfs::level_map::ImageJob>, String> {
        if Kit::parse(level).is_some() {
            return Ok(None);
        }
        self.levels.image_job(level, sandbox)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_built_in_kit_keys_are_variants() {
        for key in [
            "lockout",
            "halo1/lockout",
            "firefight/unknown/m-1/01",
            "firefight/lockout/m-1",
        ] {
            assert!(Kit::parse(key).is_none(), "{key}");
        }
        let kit = Kit::parse("firefight/lockout/m-1/01").unwrap();
        assert_eq!((kit.base, kit.alias), ("lockout", "m-1"));
    }

    #[test]
    fn only_the_multiplayer_cast_changes_the_kit() {
        let mut m = Mix::uniform("halo2");
        m.characters = "halo1".into();
        m.bipeds = "halo3".into();
        m.multiplayer_characters = Some("halo2".into());
        assert_eq!(kit_mix(&m.id()).unwrap(), None);
        m.multiplayer_characters = Some(NATIVE.into());
        assert_eq!(kit_mix(&m.id()).unwrap(), None);
        m.multiplayer_characters = Some("halo1".into());
        let id = kit_mix(&m.id()).unwrap().unwrap();
        let resolved = Mix::parse(&id)
            .unwrap()
            .for_multiplayer()
            .resolve_native("halo2");
        assert_eq!(resolved.characters, "halo1");
        assert_eq!(resolved.bipeds, "halo2");
        assert_eq!(resolved.gameplay, "halo2");
        assert_eq!(kit_mix("halo1").unwrap().as_deref(), Some(id.as_str()));
    }
}

#[test]
#[ignore = "requires Lockout and imported Halo 1 and Halo 3 AI bodies in H2_DATA"]
fn built_in_lockout_uses_the_multiplayer_cast_from_the_real_store() {
    use map::{FourCC, TagQuery};
    use workspace::sandbox;
    let store = super::root(&content::store::default_data_root());
    let dirs = sandbox::checkout_dirs(&std::env::current_dir().unwrap()).unwrap();
    let set = sandbox::resolve_in(sandbox::read_dirs(&dirs).unwrap(), &store).unwrap();
    let images = std::env::temp_dir().join(format!("kit-cast-{}", std::process::id()));
    let levels = SandboxLevels::new(store.clone(), images.clone(), set, Vec::new());
    let mut levels = KitLevels {
        levels,
        store: store.clone(),
    };
    let key = "firefight/lockout/m-lockout/test";
    assert!(levels.image(key, NATIVE).unwrap().is_none());
    let mut previous = None;
    for (cast, path) in [
        ("halo1", r"halo1\characters\elite\elite"),
        ("halo3", r"halo3\objects\characters\elite\mp_elite\mp_elite"),
    ] {
        let mut mix = Mix::uniform("halo2");
        mix.multiplayer_characters = Some(cast.into());
        let id = mix.id();
        let expected = levels.id(key, &id).unwrap().unwrap();
        assert_ne!(previous.as_ref(), Some(&expected));
        levels.build_job(key, &id).unwrap().unwrap()().unwrap();
        let image = levels.image(key, &id).unwrap().unwrap();
        assert_eq!(image.id, expected);
        let file = vfs::store_map::open_image("m-lockout", &image, store.join("raw")).unwrap();
        let mut map = map::Map::from_reader(file).unwrap();
        assert_eq!(map.header().name, "m-lockout");
        map.validate_checksum().unwrap();
        let unit = |path: &str| {
            map.tag(TagQuery::NameInGroup(path, FourCC(*b"bipd")))
                .unwrap()
                .id
        };
        let selected = unit(path);
        assert_ne!(selected, unit(r"objects\characters\elite\elite_mp"));
        let ai = map.tag(r"firefight\characters\elite").unwrap().id;
        let body = map.read_tag_bytes(ai).unwrap();
        assert_eq!(
            u32::from_le_bytes(body[0x10..0x14].try_into().unwrap()),
            selected.0
        );
        previous = Some(expected);
    }
    assert!(levels.image(key, "halo2").unwrap().is_none());
    std::fs::remove_dir_all(images).unwrap();
}
