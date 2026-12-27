//! Private tags of a single generated map. The overlay is dropped with
//! the map build. It has no document, tag store or package writer.

use std::collections::HashMap;

use anyhow::{Context, Result, ensure};
use content_kit::stage::kit::Facts;
use content_kit::stage::map::StageSource;
use content_kit::stage::texture::Image;
use tags::repo::{self, Body, LooseTag, LowDetail, RawRes, TagFormat, TagKey, TagSource};

use super::Effects;

mod armour;
mod contacts;
mod pulse;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pulse {
    Touch,
    Roll,
    Skid,
    Land,
}

pub(super) struct Layer<'a> {
    tags: StageSource<'a>,
    pixels: HashMap<RawRes, Vec<u8>>,
}

impl<'a> Layer<'a> {
    pub(super) fn new(base: &'a mut dyn TagSource) -> Self {
        Self {
            tags: StageSource { base, own: Default::default(), hidden: Default::default() },
            pixels: HashMap::new(),
        }
    }

    fn put(&mut self, tag: LooseTag) {
        self.tags.own.insert(tag.key.clone(), tag);
    }

    /// Convert bitmap block fixups to the name-based references the fresh
    /// builder resolves. No store lookup or commit takes place.
    fn bitmap(&mut self, key: TagKey, image: &Image) -> Result<()> {
        let made = content_kit::texture::with_alpha(image)?;
        ensure!(key.group == made.group, "{key} is not a bitmap");
        let mut built = h1_store::Built::new(
            key, &made.root, &made.raw, Some(map::converted::SELF_ID), &h1_store::Refs::new(), None,
        )?;
        let Body::Tree(tree) = &mut built.tag.body else { anyhow::bail!("Expected a bitmap tree") };
        // The helper also serves converted assets. This one is an original
        // Halo 2 picture with no other game's payload.
        tree.format = TagFormat::Halo2;
        self.pixels.extend(tree.raws.iter().cloned().zip(built.raws));
        self.put(built.tag);
        Ok(())
    }

    pub(super) fn install(
        &mut self,
        mode: Effects,
        globals: &TagKey,
        facts: &mut Facts,
        biped: &str,
        subject: &TagKey,
    ) -> Result<()> {
        if mode == Effects::Off {
            return Ok(());
        }
        pulse::install(self, mode == Effects::Glow).context("making the contact pictures")?;
        contacts::install(self, globals, facts).context("assigning the grid material")?;
        armour::install(self, globals, biped, subject).context("dressing the player")?;
        Ok(())
    }
}

impl TagSource for Layer<'_> {
    fn keys(&self) -> Vec<TagKey> {
        self.tags.keys()
    }

    fn read(&mut self, key: &TagKey) -> repo::Result<Option<LooseTag>> {
        self.tags.read(key)
    }

    fn raw(&mut self, raw: &RawRes) -> repo::Result<Vec<u8>> {
        match self.pixels.get(raw) {
            Some(pixels) => Ok(pixels.clone()),
            None => self.tags.raw(raw),
        }
    }

    fn groups(&self) -> Vec<map::TagGroup> {
        self.tags.groups()
    }

    fn low_detail_region(&mut self, key: &TagKey) -> repo::Result<Option<LowDetail>> {
        self.tags.low_detail_region(key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{Kind, course, range};
    use content_kit::stage::{fixture, kit};
    use content_kit::stage::map::{child, set_block};
    use scenario_edit::{BlockKind, scenario::{Scenario, Value}};
    use tags::repo::{Node, Tree};

    #[test]
    fn packed_range_keeps_the_players_materials_and_contacts_private() {
        let (mut src, mut base) = fixture::make();
        armour::add_player(&mut src);
        let foot = TagKey::new(map::FourCC(*b"foot"), r"invented\contacts");
        let globals = src.tags.iter_mut().find(|t| t.key == base.globals).unwrap();
        let Body::Tree(tree) = &mut globals.body else { panic!() };
        let list = child(tree, 0, 0x150).unwrap();
        workspace::sandbox_globals::set_ref(&mut tree.nodes[list as usize], 0xac, Some(&foot));
        let node = |size: u32, count: u32| Node {
            size, count, bytes: vec![0; (size * count) as usize], align: 4, ..Node::default()
        };
        let mut table = Tree { nodes: vec![node(8, 1)], ..Tree::default() };
        set_block(&mut table, 0, 0, node(0x18, 21));
        src.tags.push(LooseTag { key: foot, body: Body::Tree(table) });
        base.keys = src.keys();
        base.strings.resize(0x22c, None);
        base.strings[0x22b] = Some("impact".into());
        let original = src.tags.clone();
        for mode in [Effects::Full, Effects::Glow, Effects::Off] {
            let subject = TagKey::new(kit::MODE, "suit");
            let bytes = range::cut(&mut src, &base, subject.clone(), mode).unwrap();
            let mut map = map::Map::from_reader(std::io::Cursor::new(bytes)).unwrap();
            let has = |k: &TagKey| map.tags().iter().any(|t| {
                t.group == k.group && t.name.as_deref() == Some(k.path.as_str())
            });
            assert!(has(&subject));
            for kind in [Pulse::Touch, Pulse::Land, Pulse::Roll, Pulse::Skid] {
                assert_eq!(has(&pulse::key(kind)), mode != Effects::Off);
            }
            for name in ["body", "hands_0"] {
                let key = TagKey::new(kit::MODE, format!(r"ick_range\armour\{name}"));
                assert_eq!(has(&key), mode != Effects::Off);
            }
            let ring = TagKey::new(kit::BITM, r"ick_range\contacts\ring_0");
            assert_eq!(has(&ring), mode == Effects::Full);
            let scenario = Scenario::read(&mut map).unwrap();
            let starts = BlockKind::StartingLocations;
            assert_eq!(scenario.block(starts).len(), 1);
            match scenario.get(starts, 0, "position").unwrap() {
                Value::Vec3(p) => assert_eq!(p, course::SPOT.stand(Kind::Fire)),
                other => panic!("{other:?}"),
            }
            assert_eq!(src.tags, original);
        }
    }

    #[test]
    fn generated_alpha_lives_only_in_the_build() {
        let (mut src, _) = fixture::make();
        let key = TagKey::new(kit::BITM, r"ick_range\coverage");
        {
            let mut layer = Layer::new(&mut src);
            layer.bitmap(key.clone(), &Image::new(8, 8, [16, 23, 55, 40])).unwrap();
            let bitmap = layer.read(&key).unwrap().unwrap();
            let tree = bitmap.tree().unwrap();
            assert_eq!(tree.format, TagFormat::Halo2);
            assert!(tree.losses.is_empty());
            let picture = skybox::Picture::read(&mut layer, &key).unwrap();
            assert!(picture.rgba.chunks_exact(4).all(|p| p[3].abs_diff(40) <= 1));
        }
        assert!(src.read(&key).unwrap().is_none());
    }
}
