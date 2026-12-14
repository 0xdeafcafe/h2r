//! Render-only changes for CE equipment. The sandbox builds these tags
//! on demand in its own image. A native build reads the unmodified store.
mod materials;

use std::collections::{BTreeMap, HashMap};
use std::io::{Error, ErrorKind, Result};

use h1_assets::models::{SELF_ID, h1, kit::Item, kit_fit, mode};
use h1_store::{Built, Refs};
use map::FourCC;
use tags::repo::{Body, LooseTag, RawRes, TagKey, TagSource};

use crate::model_rig;

struct Port {
    item: Item,
    role: &'static str,
    world: &'static str,
    first: &'static str,
}

const PORTS: &[Port] = &[
    Port {
        item: Item::Pistol,
        role: "weapon.brute.plasma",
        world: r"halo1\weapons\brute plasma pistol\brute plasma pistol",
        first: r"halo1\weapons\brute plasma pistol\fp\fp",
    },
    Port {
        item: Item::Spiker,
        role: "weapon.spiker",
        world: r"halo3\objects\weapons\rifle\spike_rifle\spike_rifle",
        first: r"halo3\objects\weapons\rifle\spike_rifle\fp_spike_rifle\fp_spike_rifle",
    },
    Port {
        item: Item::Shot,
        role: "weapon.brute.shot",
        world: r"objects\weapons\support_low\brute_shot\brute_shot",
        first: r"objects\weapons\support_low\brute_shot\fp_brute_shot\fp_brute_shot",
    },
    Port {
        item: Item::Hammer,
        role: "weapon.gravity.hammer",
        world: r"halo3\objects\weapons\melee\gravity_hammer\gravity_hammer",
        first: r"halo3\objects\weapons\melee\gravity_hammer\fp_gravity_hammer\fp_gravity_hammer",
    },
];

/// An installed role must name this exact item. In particular the ordinary
/// plasma pistol has its own mesh even if it fills the Brute pistol alias.
pub struct Model {
    port: &'static Port,
    first_person: bool,
}

impl Model {
    pub fn for_key(key: &TagKey) -> Option<Self> {
        if key.group != FourCC(*b"mode") {
            return None;
        }
        let port = PORTS
            .iter()
            .find(|p| key.path == p.world || key.path == p.first)?;
        Some(Self {
            port,
            first_person: key.path == port.first,
        })
    }

    pub fn role(&self) -> &'static str {
        self.port.role
    }

    pub fn matches_weapon(&self, key: &TagKey) -> bool {
        key.group == FourCC(*b"weap") && key.path == self.port.world
    }

    fn build(&self, source: &LooseTag, slots: &[TagKey]) -> Result<Built> {
        let mut rig = model_rig::read(source)?;
        rig.shaders = vec![
            h1::ShaderRef {
                group: h1_map::Group::new(b"soso"),
                tag: h1_map::TagId::NONE,
                permutation: 0,
            };
            slots.len()
        ];
        kit_fit::fit(self.port.item, self.first_person, &mut rig)?;
        let mut refs = Refs::new();
        let options = mode::ModelOptions {
            shaders: slots.iter().map(|key| refs.id(key)).collect(),
            strips: false,
        };
        let mesh = mode::convert_model(&rig, &source.key.path, &options).map_err(Error::other)?;
        let mut result = Built::new(
            source.key.clone(),
            &mesh.root,
            &mesh.raw,
            Some(SELF_ID),
            &refs,
            None,
        )
        .map_err(Error::other)?;
        let original = source
            .tree()
            .ok_or_else(|| Error::other("missing source model"))?;
        let Body::Tree(target) = &mut result.tag.body else {
            return Err(Error::other("expected a rebuilt model tree"));
        };
        model_rig::preserve_rig(original, target)?;
        target.format = original.format;
        target.losses.clone_from(&original.losses);
        Ok(result)
    }
}

/// A single shared palette per built image. Meshes are cached alongside
/// the other rewritten tags by the sandbox source.
#[derive(Default)]
pub struct Palette {
    slots: Vec<TagKey>,
    tags: BTreeMap<TagKey, LooseTag>,
    bytes: HashMap<[u8; 32], Vec<u8>>,
}

impl Palette {
    pub fn keys(&self) -> impl Iterator<Item = &TagKey> {
        self.tags.keys()
    }
    pub fn get(&self, key: &TagKey) -> Option<&LooseTag> {
        self.tags.get(key)
    }
    pub fn raw(&self, raw: &RawRes) -> Option<&[u8]> {
        self.bytes
            .get(&raw.hash)
            .filter(|data| data.len() == raw.len as usize)
            .map(Vec::as_slice)
    }

    fn unpack(&mut self, built: Built) -> Result<LooseTag> {
        let tree = built
            .tag
            .tree()
            .ok_or_else(|| Error::other("expected a built tree"))?;
        if tree.raws.len() != built.raws.len() {
            return Err(Error::new(
                ErrorKind::InvalidData,
                "missing CE model resources",
            ));
        }
        for (raw, data) in tree.raws.iter().zip(built.raws) {
            self.bytes.entry(raw.hash).or_insert(data);
        }
        Ok(built.tag)
    }

    pub fn render_model(
        &mut self,
        repo: &mut dyn TagSource,
        model: Model,
        source: &LooseTag,
    ) -> Result<LooseTag> {
        if self.slots.is_empty() {
            let (slots, assets) = materials::build(repo)?;
            for asset in assets {
                let tag = self.unpack(asset)?;
                self.tags.insert(tag.key.clone(), tag);
            }
            self.slots = slots;
        }
        self.unpack(model.build(source, &self.slots)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn world_and_first_person_are_scoped_to_their_exact_weapon() {
        for port in PORTS {
            for path in [port.first, port.world] {
                let key = TagKey::new(FourCC(*b"mode"), path);
                let model = Model::for_key(&key).unwrap();
                assert_eq!(model.role(), port.role);
                assert_eq!(model.first_person, path == port.first);
                assert!(!model.matches_weapon(&key));
                let weapon = TagKey::new(FourCC(*b"weap"), port.world);
                assert!(model.matches_weapon(&weapon));
                assert!(Model::for_key(&weapon).is_none());
            }
        }
        for path in [
            r"halo1\weapons\plasma pistol\plasma pistol",
            r"halo1\weapons\plasma pistol\fp\fp",
            r"halo3\objects\weapons\support_low\brute_shot\brute_shot",
        ] {
            assert!(Model::for_key(&TagKey::new(FourCC(*b"mode"), path)).is_none());
        }
    }

    /// Check the converted models against the real animation rigs. The
    /// Brute pistol's private source is a copy of the CE pistol, so read
    /// that rig directly even when the private item has yet to be imported.
    #[test]
    #[ignore = "requires the three extracted tag sets in H2_TAGS"]
    fn disc_kit_preserves_eight_rigs_and_shares_one_palette() {
        use tags::repo::{TagRepo, sha256};
        let root = std::env::var_os("H2_TAGS").expect("set H2_TAGS");
        let mut repo = TagRepo::open(std::path::PathBuf::from(root)).unwrap();
        let mut palette = Palette::default();
        for port in PORTS {
            for path in [port.world, port.first] {
                let key = TagKey::new(FourCC(*b"mode"), path);
                let src = TagKey::new(
                    key.group,
                    path.replace("brute plasma pistol", "plasma pistol"),
                );
                let mut original = repo
                    .read(&src)
                    .unwrap()
                    .unwrap_or_else(|| panic!("missing {src}"));
                original.key = key.clone();
                let converted = palette
                    .render_model(&mut repo, Model::for_key(&key).unwrap(), &original)
                    .unwrap_or_else(|e| panic!("{key}: {e}"));
                let a = original.tree().unwrap();
                let b = converted.tree().unwrap();
                assert_eq!(converted.key, key);
                assert_eq!(a.format, b.format);
                assert_eq!(
                    model_rig::markers(a).unwrap(),
                    model_rig::markers(b).unwrap()
                );
                assert_eq!(
                    model_rig::read(&original).unwrap(),
                    model_rig::read(&converted).unwrap()
                );
                assert_eq!(
                    a.nodes[model_rig::block(a, 0, 0x48, 0x60).unwrap()],
                    b.nodes[model_rig::block(b, 0, 0x48, 0x60).unwrap()]
                );
                assert!(!b.raws.is_empty());
                for raw in &b.raws {
                    assert_eq!(sha256(palette.raw(raw).unwrap()), raw.hash);
                    assert!(!a.raws.iter().any(|src| src.hash == raw.hash));
                }
                let refs = converted.references();
                assert_eq!(palette.slots.len(), 9);
                assert!(palette.slots.iter().all(|s| refs.contains(s)));
                assert_eq!(palette.keys().count(), 18);
                let stored = repo.read(&src).unwrap().unwrap();
                assert_eq!(stored.body, original.body);
            }
        }
        for key in palette.keys() {
            let tag = palette.get(key).unwrap();
            for raw in &tag.tree().unwrap().raws {
                assert_eq!(sha256(palette.raw(raw).unwrap()), raw.hash);
            }
            for link in tag.references() {
                assert!(
                    palette.get(&link).is_some() || repo.read(&link).unwrap().is_some(),
                    "{key} needs {link}"
                );
            }
        }
    }
}
