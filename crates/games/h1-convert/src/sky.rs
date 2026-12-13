//! The Halo 1 level's own skies (`h1sky`) in place of the base's.
//!
//! Each sky the Halo 1 scenario names (`scnr` skies) is converted with its
//! model, lights and fog by [`h1_assets::sky::convert::sky_from_map`] and added as a
//! new tag. The base scenario's skies block (`scnr +0x08`, count; `+0x0c`,
//! pointer; 8-byte tag references) then names Halo 1's skies, element `k`
//! Halo 1's sky `k`, and its count is Halo 1's ([`install_scenario`]):
//! written in place when the base's block holds that many, in a new array
//! appended to the pinned metadata when it holds fewer (up to
//! [`MAX_SKIES`]). Each converted cluster keeps Halo 1's sky index
//! ([`crate::clusters`]).
//!
//! Every authored sky material requires a rebuilt shader before installation.

use map::build::{Block, FixupKind, TagPayload, TagSet};
use map::{FourCC, TagId};
use tags::shader::SHAD;

use crate::sky_shaders::{H1SkyShader, Recipe, SkyTemplates, read_h1, recipe};
use crate::{Error, Result};

/// `scnr` skies block field (count; pointer at `+4`) and element size.
pub const SKIES: usize = 0x08;
/// Skies element: an 8-byte tag reference.
pub const SKY: usize = 8;

/// One converted sky, ready to add.
#[derive(Debug, Clone)]
pub struct Sky {
    /// The Halo 1 sky's tag path (the new tag's name).
    pub name: String,
    source_map: String,
    pub sky: h1_assets::sky::h1::Sky,
    /// Its render model's path and conversion.
    pub model: Option<(String, h1_assets::models::Converted)>,
    /// `sky +0x14`: the least that keeps the sky behind the level
    /// ([`h1_assets::sky::convert::model_scale`]).
    pub model_scale: f32,
    /// Halo 1's shader of each model material, where it reads.
    pub shaders: Vec<Option<H1SkyShader>>,
    /// The Halo 1 bitmaps they draw: (Halo 1 id, name, conversion).
    pub bitmaps: Vec<(h1_map::TagId, String, h1_assets::models::Converted)>,
    /// Opaque copies of the pictures drawn without their own alpha
    /// ([`H1SkyShader::opaque_picture`]), named [`opaque_name`].
    pub opaque_bitmaps: Vec<(h1_map::TagId, String, h1_assets::models::Converted)>,
    /// Per sky light, its lens flare ([`crate::lens`]), where it has one
    /// that reads.
    pub flares: Vec<Option<crate::lens::Flare>>,
}

/// The level's skies, and why any didn't convert.
#[derive(Debug, Clone, Default)]
pub struct Skies {
    pub skies: Vec<Sky>,
    pub notes: Vec<String>,
    /// The native programs the rebuilt sky materials use
    /// ([`crate::sky_shaders::sky_templates`]).
    pub templates: SkyTemplates,
}

/// The name of a bitmap's opaque copy ([`Sky::opaque_bitmaps`]).
pub fn opaque_name(name: &str) -> String {
    format!("{name} opaque")
}

/// `mode` materials block (count; pointer at `+4`), element size, and the
/// shader reference's datum in an element.
pub const MODE_MATERIALS: usize = 0x60;
pub const MODE_MATERIAL: usize = 0x20;
pub const MATERIAL_SHADER: usize = 0x08;

/// Points material `k` of the converted `mode` tree `root` at `shader`.
/// False when it has no such material.
pub fn set_material_shader(root: &mut Block, k: usize, shader: TagId) -> bool {
    let Some(materials) = root.fixups.iter_mut().find_map(|f| match &mut f.kind {
        FixupKind::Block { child, .. } if f.offset == MODE_MATERIALS as u32 => Some(child),
        _ => None,
    }) else {
        return false;
    };
    let at = (k * MODE_MATERIAL + MATERIAL_SHADER) as u32;
    materials.fixups.iter_mut().any(|f| match &mut f.kind {
        FixupKind::TagRef(id) if f.offset == at => {
            *id = shader;
            true
        }
        _ => false,
    })
}

impl Sky {
    /// Reads and converts the Halo 1 sky `tag`: its model, and its
    /// model's shaders and their bitmaps.
    pub fn from_map(h1: &h1_map::H1Map, tag: &h1_map::Tag) -> Result<Self> {
        let f = h1_assets::sky::convert::sky_from_map(h1, tag)
            .map_err(|e| Error::Sky(format!("{}: {e}", tag.name)))?;
        let shaders = f
            .shaders
            .iter()
            .map(|&id| {
                let shader = h1.tag(id)?;
                read_h1(h1, id).map(Some).ok_or_else(|| {
                    Error::no_rebuild(
                        &h1.header().name,
                        &shader.name,
                        format!("{} sky material", shader.group),
                    )
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let mut bitmaps = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for m in shaders.iter().flatten().flat_map(|s| &s.maps) {
            if !seen.insert(m.bitmap) {
                continue;
            }
            let t = h1.tag(m.bitmap)?;
            let (_, c, _) = h1_assets::bitmaps::convert_bitmap(h1, t)
                .map_err(|e| Error::no_rebuild(&h1.header().name, &t.name, e))?;
            bitmaps.push((m.bitmap, t.name.clone(), c));
        }
        let mut opaque_bitmaps = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for s in shaders.iter().flatten() {
            let Some(k) = s.opaque_picture() else {
                continue;
            };
            let id = s.maps[k].bitmap;
            if !seen.insert(id) {
                continue;
            }
            let t = h1.tag(id)?;
            let (_, c, _) = h1_assets::bitmaps::convert::convert_bitmap_opaque(h1, t)
                .map_err(|e| Error::no_rebuild(&h1.header().name, &t.name, e))?;
            opaque_bitmaps.push((id, opaque_name(&t.name), c));
        }
        let flares = f
            .sky
            .lights
            .iter()
            .map(|l| {
                (!l.lens_flare.id.is_none())
                    .then(|| {
                        let tag = h1.tag(l.lens_flare.id)?;
                        crate::lens::Flare::read(h1, tag.id)
                            .map_err(|e| Error::no_rebuild(&h1.header().name, &tag.name, e))
                    })
                    .transpose()
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Self {
            source_map: h1.header().name.clone(),
            name: tag.name.clone(),
            flares,
            sky: f.sky,
            model: f.model,
            model_scale: f.model_scale,
            shaders,
            bitmaps,
            opaque_bitmaps,
        })
    }

    /// Adds the sky to `set`: its bitmaps, a rebuilt shader per material
    /// (`templates`), the model and the sky; returns the sky's datum. A
    /// missing material fails conversion with its source path.
    pub fn install(&self, set: &mut TagSet, templates: &SkyTemplates) -> Result<TagId> {
        let err = |e: &dyn std::fmt::Display| Error::Sky(format!("{}: {e}", self.name));
        let model = match &self.model {
            Some((n, c)) => {
                let mut c = c.clone();
                let mut extended;
                let templates = if let Some(shader) = self.shaders.iter().flatten().find(|s| {
                    set.converted(SHAD, &s.name).is_none()
                        && recipe(s).is_some_and(|r| {
                            matches!(r, Recipe::Clouds { .. }) && templates.layout(r).is_none()
                        })
                }) {
                    extended = templates.clone();
                    extended.library.install_sky_clouds(set).map_err(|e| {
                        Error::no_rebuild(&self.source_map, &shader.name, e)
                    })?;
                    &extended
                } else {
                    templates
                };
                // Include the authored detail layers for generated domes.
                // A picture drawn opaque uses its converted copy below.
                let drawn: std::collections::HashSet<h1_map::TagId> = self
                    .shaders
                    .iter()
                    .flatten()
                    .filter(|s| set.converted(SHAD, &s.name).is_none())
                    .flat_map(|s| {
                        let picture = s.opaque_picture();
                        s.drawn(templates)
                            .into_iter()
                            .filter(move |k| Some(*k) != picture)
                            .filter_map(|k| s.maps.get(k).map(|m| m.bitmap))
                    })
                    .collect();
                let mut ids = std::collections::HashMap::new();
                for (h1id, name, b) in self.bitmaps.iter().filter(|b| drawn.contains(&b.0)) {
                    let id = match set.converted(b.group, name) {
                        Some(id) => id,
                        None => b.clone().install(set, name).map_err(|e| err(&e))?,
                    };
                    ids.insert(*h1id, id);
                }
                let mut opaque = std::collections::HashMap::new();
                for (h1id, name, b) in &self.opaque_bitmaps {
                    let id = match set.converted(b.group, name) {
                        Some(id) => id,
                        None => b.clone().install(set, name).map_err(|e| err(&e))?,
                    };
                    opaque.insert(*h1id, id);
                }
                set.add_group(SHAD, None, None);
                for (k, s) in self.shaders.iter().enumerate() {
                    let copy = match s {
                        Some(s) => match set.converted(SHAD, &s.name) {
                            Some(id) => Some(id),
                            None => {
                                let picture = s.opaque_picture();
                                let maps: Vec<_> = s
                                    .maps
                                    .iter()
                                    .enumerate()
                                    .map(|(j, m)| {
                                        let id = if Some(j) == picture {
                                            opaque.get(&m.bitmap)
                                        } else {
                                            ids.get(&m.bitmap)
                                        };
                                        id.map(|&id| (id, m.scale, m.lod_offset))
                                    })
                                    .collect();
                                let tree = if let Some(dome) = &s.dome {
                                    let stem = dome.install(set)?;
                                    Some(dome.instance(stem, &maps)?)
                                } else {
                                    recipe(s).and_then(|r| templates.copy(r, &maps, r.scroll(s)))
                                };
                                match tree {
                                    Some(tree) => {
                                        let id =
                                            set.add_tag(SHAD, &s.name, TagPayload::Built(tree))?;
                                        set.record_conversion(SHAD, &s.name, id);
                                        Some(id)
                                    }
                                    None => None,
                                }
                            }
                        },
                        None => None,
                    };
                    let id = copy.ok_or_else(|| {
                        Error::no_rebuild(
                            &self.source_map,
                            s.as_ref().map_or(n, |s| &s.name),
                            format!(
                                "sky {} material {k} lacks its shader program or bitmap",
                                self.name
                            ),
                        )
                    })?;
                    if !set_material_shader(&mut c.root, k, id) {
                        return Err(Error::no_rebuild(
                            &self.source_map,
                            n,
                            format!("missing material {k}"),
                        ));
                    }
                }
                Some((n.as_str(), c))
            }
            None => None,
        };
        // Each light's lens flare (`sky` light `+0x14`; E `0x0003eec0`
        // submits it), with its bitmap; one that doesn't install stays null.
        let flares: Vec<Option<TagId>> = self
            .flares
            .iter()
            .map(|f| f.as_ref().map(|f| f.install(set)).transpose())
            .collect::<Result<_>>()?;
        h1_assets::sky::convert::install_sky_with_flares(
            set,
            &self.sky,
            model,
            &self.name,
            self.model_scale,
            &flares,
        )
        .map_err(|e| err(&e))
    }
}

/// Converts every sky the Halo 1 scenario names.
pub fn read(h1: &h1_map::H1Map) -> Result<Skies> {
    let mut out = Skies::default();
    for r in h1.multiplayer()?.skies {
        if !r.id.is_none() {
            out.skies.push(Sky::from_map(h1, h1.tag(r.id)?)?);
        }
    }
    Ok(out)
}

impl Skies {
    /// Adds each sky ([`Sky::install`]) to `set`; returns their datums.
    pub fn install(&self, set: &mut TagSet) -> Result<Vec<TagId>> {
        self.skies
            .iter()
            .map(|s| s.install(set, &self.templates))
            .collect()
    }
}

/// The most skies a scenario can name: a cluster names its sky as a
/// signed byte (`+0x6e`, E `0x0014b38d` `movsx`), -1 for none, so index
/// 127 is the last. The engine checks the index against the block's count
/// and reads the reference (`0x0014b3b7`..`0x0014b3c4`); no array of its
/// own is sized by it.
pub const MAX_SKIES: usize = 128;

/// Names Halo 1's skies `ids` in the set's pinned scenario. When they fit
/// the base's skies block they are written in place ([`patch_scenario`]);
/// when there are more (Gephyrophobia's two) the block
/// gets a new array appended to the pinned metadata, recorded as grown
/// ([`map::build::GrownTag`]) with the base's array as replaced, as the
/// globals' damage table grows (`h1_objects::player_damage`). Returns the
/// elements written.
pub fn install_scenario(set: &mut TagSet, ids: &[TagId]) -> Result<usize> {
    if ids.len() > MAX_SKIES {
        return Err(Error::Sky(format!(
            "{} skies; a cluster names at most {MAX_SKIES}",
            ids.len()
        )));
    }
    let scenario = set.scenario;
    let tag = set.tag_mut(scenario).ok_or(Error::Invalid("no scenario"))?;
    let TagPayload::Pinned { address, bytes } = &mut tag.payload else {
        return Err(Error::Invalid("the base scenario should be pinned"));
    };
    let word = |b: &[u8], at: usize| -> Result<u32> {
        b.get(at..at + 4)
            .map(|b| u32::from_le_bytes(b.try_into().expect("4")))
            .ok_or(Error::Invalid("scenario skies outside the tag"))
    };
    let count = word(bytes, SKIES)?;
    if ids.len() <= count as usize {
        return patch_scenario(bytes, *address, ids);
    }
    let old = word(bytes, SKIES + 4)?;
    let pinned = set
        .pinned
        .as_ref()
        .ok_or(Error::Invalid("no pinned metadata for the grown skies"))?;
    let offset = pinned
        .metadata_size
        .checked_next_multiple_of(16)
        .ok_or(Error::Invalid("metadata size overflow"))?;
    let region = pinned
        .metadata_base
        .checked_add(offset)
        .ok_or(Error::Invalid("metadata address overflow"))?;
    let mut array = vec![0; ids.len() * SKY];
    for (k, id) in ids.iter().enumerate() {
        array[k * SKY..k * SKY + 4].copy_from_slice(&FourCC(*b"sky ").as_u32().to_le_bytes());
        array[k * SKY + 4..k * SKY + 8].copy_from_slice(&id.0.to_le_bytes());
    }
    let len = array.len() as u32;
    let Some(TagPayload::Pinned { bytes, .. }) = set.tag_mut(scenario).map(|t| &mut t.payload)
    else {
        unreachable!("read above");
    };
    bytes[SKIES..SKIES + 4].copy_from_slice(&(ids.len() as u32).to_le_bytes());
    bytes[SKIES + 4..SKIES + 8].copy_from_slice(&region.to_le_bytes());
    let pinned = set.pinned.as_mut().expect("read above");
    pinned.metadata_size = offset + len;
    pinned.unowned.push((region, array));
    pinned.grown.push(map::build::GrownTag {
        tag: scenario,
        region,
        replaced: if count > 0 { vec![(old, count * SKY as u32)] } else { Vec::new() },
    });
    Ok(ids.len())
}

/// Points every element of the skies block of a scenario payload (loaded
/// at `address`) at `ids` (module docs). Returns the elements rewritten.
pub fn patch_scenario(scnr: &mut [u8], address: u32, ids: &[TagId]) -> Result<usize> {
    let word = |b: &[u8], at: usize| -> Result<u32> {
        b.get(at..at + 4)
            .map(|b| u32::from_le_bytes(b.try_into().expect("4")))
            .ok_or(Error::Invalid("scenario skies outside the tag"))
    };
    let count = word(scnr, SKIES)? as usize;
    if ids.len() > count {
        return Err(Error::Invalid(
            "source sky palette exceeds pinned scenario capacity",
        ));
    }
    if ids.is_empty() {
        scnr[SKIES..SKIES + 4].fill(0);
        return Ok(0);
    }
    let start = word(scnr, SKIES + 4)?.wrapping_sub(address) as usize;
    if start + count * SKY > scnr.len() {
        return Err(Error::Invalid("scenario skies outside the tag"));
    }
    scnr[SKIES..SKIES + 4].copy_from_slice(&(ids.len() as u32).to_le_bytes());
    for (k, id) in ids.iter().enumerate() {
        let at = start + k * SKY;
        scnr[at..at + 4].copy_from_slice(&FourCC(*b"sky ").as_u32().to_le_bytes());
        scnr[at + 4..at + 8].copy_from_slice(&id.0.to_le_bytes());
    }
    Ok(ids.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sky_element_names_a_halo1_sky() {
        let address: u32 = 0x1000;
        let mut b = vec![0u8; 0x40];
        b[SKIES..SKIES + 4].copy_from_slice(&3u32.to_le_bytes());
        b[SKIES + 4..SKIES + 8].copy_from_slice(&(address + 0x20).to_le_bytes());
        let ids = [TagId(0xe1000010), TagId(0xe1010011)];
        assert_eq!(patch_scenario(&mut b, address, &ids).unwrap(), 2);
        let datum =
            |k: usize| u32::from_le_bytes(b[0x24 + 8 * k..0x28 + 8 * k].try_into().unwrap());
        assert_eq!(
            [datum(0), datum(1)],
            [ids[0].0, ids[1].0]
        );
        assert_eq!(b[0x20..0x24], FourCC(*b"sky ").as_u32().to_le_bytes());
        assert_eq!(patch_scenario(&mut b, address, &[]).unwrap(), 0);
        assert_eq!(&b[SKIES..SKIES + 4], &0u32.to_le_bytes());
    }

    /// A pinned set whose scenario's skies block holds `count` elements at
    /// `+0x20`.
    fn pinned_set(count: u32) -> (TagSet, u32) {
        const BASE: u32 = 0x8030_0000;
        let mut set = TagSet::new(map::CacheType::Multiplayer, "map", "scenario");
        set.pinned = Some(map::build::PinnedImage {
            header: Vec::new(),
            file: Vec::new(),
            file_in_source: 0,
            tables: [(0, 0); 5],
            index: Vec::new(),
            index_entries_end: 0,
            index_size: 0,
            bsp_size: 0,
            metadata_base: BASE,
            metadata_size: 0x41,
            unowned: Vec::new(),
            grown: Vec::new(),
        });
        let mut bytes = vec![0u8; 0x40];
        bytes[SKIES..SKIES + 4].copy_from_slice(&count.to_le_bytes());
        bytes[SKIES + 4..SKIES + 8].copy_from_slice(&(BASE + 0x20).to_le_bytes());
        set.scenario = set
            .add_tag(FourCC(*b"scnr"), "scenario", TagPayload::Pinned { address: BASE, bytes })
            .unwrap();
        (set, BASE)
    }

    fn skies_field(set: &TagSet) -> [u32; 2] {
        let Some(TagPayload::Pinned { bytes, .. }) = set.tag(set.scenario).map(|t| &t.payload)
        else {
            panic!("pinned scenario");
        };
        [SKIES, SKIES + 4].map(|at| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()))
    }

    /// Gephyrophobia names two skies and the base scenario holds one: the
    /// block grows into a new array after the pinned metadata, recorded as
    /// grown with the base's array replaced, rather than being refused.
    #[test]
    fn more_halo1_skies_than_the_base_holds_grow_the_block() {
        let (mut set, base) = pinned_set(1);
        let ids = [TagId(0xe1000010), TagId(0xe1010011)];
        assert_eq!(install_scenario(&mut set, &ids).unwrap(), 2);
        let region = base + 0x50;
        assert_eq!(skies_field(&set), [2, region]);
        let p = set.pinned.as_ref().unwrap();
        assert_eq!(p.metadata_size, 0x50 + 0x10);
        let (at, array) = p.unowned.last().unwrap();
        assert_eq!(*at, region);
        let sky = FourCC(*b"sky ").as_u32().to_le_bytes();
        for (k, id) in ids.iter().enumerate() {
            assert_eq!(array[k * SKY..k * SKY + 4], sky);
            assert_eq!(array[k * SKY + 4..k * SKY + 8], id.0.to_le_bytes());
        }
        assert_eq!(p.grown.len(), 1);
        assert_eq!(p.grown[0].tag, set.scenario);
        assert_eq!(p.grown[0].region, region);
        assert_eq!(p.grown[0].replaced, [(base + 0x20, SKY as u32)]);

        // As many as the base holds: in place, nothing grown.
        let (mut set, base) = pinned_set(2);
        assert_eq!(install_scenario(&mut set, &ids).unwrap(), 2);
        assert_eq!(skies_field(&set), [2, base + 0x20]);
        assert!(set.pinned.as_ref().unwrap().grown.is_empty());

        // Past what a cluster's signed byte can index: refused.
        let many = vec![ids[0]; MAX_SKIES + 1];
        assert!(install_scenario(&mut pinned_set(1).0, &many).is_err());
    }

    /// A converted model's materials, as `h1_assets::models::mode` lays them out:
    /// each a null `+0x00` reference and its shader at `+0x08`.
    #[test]
    fn every_sky_material_names_the_shader() {
        let mut materials = Block::zeroed(MODE_MATERIAL * 3);
        for k in 0..3 {
            let at = (k * MODE_MATERIAL) as u32;
            materials.tag_ref(at, TagId::NULL);
            materials.tag_ref(at + MATERIAL_SHADER as u32, TagId::NULL);
        }
        let mut root = Block::zeroed(0x100);
        root.tag_ref(0x58, TagId::NULL);
        root.block(MODE_MATERIALS as u32, 3, materials);
        let shader = TagId(0xe000_0042);
        for k in 0..3 {
            assert!(set_material_shader(&mut root, k, shader));
        }
        assert!(!set_material_shader(&mut root, 3, shader));
        let FixupKind::Block { child, .. } = &root.fixups[1].kind else {
            panic!("materials");
        };
        let refs: Vec<(u32, TagId)> = child
            .fixups
            .iter()
            .filter_map(|f| match f.kind {
                FixupKind::TagRef(id) => Some((f.offset, id)),
                _ => None,
            })
            .collect();
        for (offset, id) in refs {
            let want = if offset as usize % MODE_MATERIAL == MATERIAL_SHADER {
                shader
            } else {
                TagId::NULL
            };
            assert_eq!(id, want, "+{offset:#x}");
        }
        // The other references are left alone.
        assert_eq!(root.fixups[0].kind, FixupKind::TagRef(TagId::NULL));
        // No materials block: nothing to do.
        assert!(!set_material_shader(&mut Block::zeroed(0x100), 0, shader));
    }
}
