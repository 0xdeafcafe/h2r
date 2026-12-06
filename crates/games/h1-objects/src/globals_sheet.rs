//! Halo 1's global sounds into the tag store
//! (docs/games/h1/assets/global-sounds.md).
//!
//! The build's globals (`matg`), multiplayer globals (`mulg`) and HUD
//! globals (`hudg`) are Halo 2's; no Halo 1 `matg` or `unhi` is a stored
//! tag. So [`to_store`] keeps what a Halo 1 build needs of them as two kinds
//! of sheet, each a loose tag in Halo 2's layout holding only those fields
//! (offsets: `h1_convert::globals::sounds`):
//!
//! | Sheet | Key | Holds, from |
//! |---|---|---|
//! | the globals sheet (`matg`) | `halo1\<globals path>.matg` | the global sounds (`+0xe0`, from Halo 1's `+0xf8`), the grenade rows' maximum, throwing effect, equipment and projectile (`+0x100`, from `+0x128`), the 43 multiplayer sounds in Halo 1's order (`+0x128` element `+0x30`, from `+0x164` element `+0x5c`), the falling distances and damage effects (`+0x140`, from `+0x188`) |
//! | a unit HUD's sheet (`hudg`), one per `unhi` | `halo1\<unhi path>.hudg` | the warning sounds as Halo 2's sound cues (`+0x418`, from `unhi +0x3c0`), each sound in both the Spartan's and the Elite's slot |
//!
//! The effects, equipment, projectiles and damage effects are converted
//! here with the object converter and stored as every object's are; the
//! sounds are named by key and stored by the asset stage. A sheet is never
//! in a level's closure: `workspace::sandbox_globals` copies its fields
//! over the build's own globals when the target sandbox names it.

use h1_map::{Group, H1Map, Tag};
use h1_store::{Source, Store, key};
use h1_convert::globals::{
    H1_GRENADE_EQUIPMENT, H1_GRENADE_PROJECTILE, H1_GRENADE_SIZE, H1_GRENADES, GRENADE_EQUIPMENT,
    GRENADE_MAXIMUM, GRENADE_PROJECTILE, GRENADE_SIZE, GRENADES, sounds as s,
};
use map::{FourCC, TagId};
use tags::repo::{Body, LooseTag, Node, Region, TagKey, Tree as LooseTree, Value};

use crate::base::Base;
use crate::convert::{Converter, local_index};
use crate::to_store::{Report, Templates, put_loose, put_tree, tree_keys};
use crate::{Error, Result};

/// One grenade type of Halo 1's globals.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Grenade<T> {
    pub maximum: i16,
    pub throwing_effect: Option<T>,
    pub equipment: Option<T>,
    pub projectile: Option<T>,
}

/// Halo 1's falling damage.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Falling<T> {
    /// The harmful falling distance (low, high).
    pub harmful: [f32; 2],
    pub maximum: f32,
    /// Falling, distance, vehicle hit environment, vehicle killed unit,
    /// vehicle collision, flaming death.
    pub damage: [Option<T>; 6],
}

/// What a Halo 1 build takes from Halo 1's globals.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Globals<T> {
    /// Entering and leaving water.
    pub sounds: Vec<Option<T>>,
    pub grenades: Vec<Grenade<T>>,
    /// In the order of `h1_convert::globals::sounds::mp`.
    pub multiplayer: Vec<Option<T>>,
    pub falling: Option<Falling<T>>,
}

/// One warning sound of a unit HUD.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cue<T> {
    pub sound: Option<T>,
    /// The conditions it plays under (shield recharging 1, shield damaged
    /// 2, shield low 4, shield empty 8, health low 0x10, ...): the same
    /// bits in both games.
    pub latched: u32,
    pub scale: f32,
}

fn word(b: &[u8], at: usize) -> Result<u32> {
    b.get(at..at + 4)
        .map(|w| u32::from_le_bytes(w.try_into().expect("4")))
        .ok_or(Error::Truncated("Halo 1 globals"))
}

fn float(b: &[u8], at: usize) -> Result<f32> {
    word(b, at).map(f32::from_bits)
}

/// The tag a 16-byte Halo 1 reference at `at` names, `None` when null.
fn reference(b: &[u8], at: usize) -> Result<Option<h1_map::TagId>> {
    let r = h1_map::TagRef::read(b, at).ok_or(Error::Truncated("Halo 1 reference"))?;
    Ok((!r.id.is_none()).then_some(r.id))
}

/// The elements of the block field at `at` of `b`, `size` bytes each.
type ReadBlock<'a> = dyn FnMut(h1_map::Block, usize) -> Result<Vec<u8>> + 'a;

fn elements(b: &[u8], at: usize, size: usize, read: &mut ReadBlock<'_>) -> Result<Vec<Vec<u8>>> {
    let blk = h1_map::Block::read(b, at).ok_or(Error::Truncated("Halo 1 block"))?;
    let bytes = read(blk, size)?;
    Ok(bytes.chunks_exact(size).map(<[u8]>::to_vec).collect())
}

/// Reads Halo 1's globals from its root bytes; `read` gives a block's
/// elements.
pub fn read_globals(root: &[u8], read: &mut ReadBlock<'_>) -> Result<Globals<h1_map::TagId>> {
    let mut g = Globals {
        sounds: Vec::new(),
        grenades: Vec::new(),
        multiplayer: Vec::new(),
        falling: None,
    };
    for e in elements(root, s::H1_SOUNDS, s::H1_SOUND_SIZE, read)? {
        g.sounds.push(reference(&e, 0)?);
    }
    for e in elements(root, H1_GRENADES, H1_GRENADE_SIZE, read)? {
        g.grenades.push(Grenade {
            maximum: i16::from_le_bytes([e[0], e[1]]),
            throwing_effect: reference(&e, s::H1_GRENADE_THROWING_EFFECT)?,
            equipment: reference(&e, H1_GRENADE_EQUIPMENT)?,
            projectile: reference(&e, H1_GRENADE_PROJECTILE)?,
        });
    }
    if let Some(mp) = elements(root, s::H1_MULTIPLAYER, s::H1_MULTIPLAYER_SIZE, read)?.first() {
        for e in elements(mp, s::H1_MULTIPLAYER_SOUNDS, s::H1_SOUND_SIZE, read)? {
            g.multiplayer.push(reference(&e, 0)?);
        }
    }
    if let Some(f) = elements(root, s::H1_FALLING, s::H1_FALLING_SIZE, read)?.first() {
        let mut damage = [None; 6];
        for (slot, at) in damage.iter_mut().zip(s::H1_FALLING_DAMAGE) {
            *slot = reference(f, at)?;
        }
        g.falling = Some(Falling {
            harmful: [float(f, s::H1_HARMFUL_FALL)?, float(f, s::H1_HARMFUL_FALL + 4)?],
            maximum: float(f, s::H1_MAXIMUM_FALL)?,
            damage,
        });
    }
    Ok(g)
}

/// Reads a Halo 1 unit HUD's (`unhi`) warning sounds from its root bytes.
pub fn read_cues(root: &[u8], read: &mut ReadBlock<'_>) -> Result<Vec<Cue<h1_map::TagId>>> {
    elements(root, s::H1_WARNING_SOUNDS, s::H1_WARNING_SOUND_SIZE, read)?
        .iter()
        .map(|e| {
            Ok(Cue {
                sound: reference(e, 0)?,
                latched: word(e, s::H1_WARNING_LATCHED)?,
                scale: float(e, s::H1_WARNING_SCALE)?,
            })
        })
        .collect()
}

// ---- the sheets ----

/// A sheet's arrays as they are built: nodes, root first.
struct Sheet {
    nodes: Vec<Node>,
}

impl Sheet {
    fn new(root_size: usize) -> Self {
        Sheet {
            nodes: vec![Node {
                bytes: vec![0; root_size],
                count: 1,
                size: root_size as u32,
                align: 4,
                fields: Vec::new(),
            }],
        }
    }

    /// A block of `count` zeroed elements of `size` at `at` of node
    /// `parent`; returns the child node.
    fn block(&mut self, parent: usize, at: usize, count: usize, size: usize, align: u32) -> usize {
        self.nodes[parent].bytes[at..at + 4].copy_from_slice(&(count as u32).to_le_bytes());
        if count == 0 {
            return usize::MAX;
        }
        let child = self.nodes.len();
        self.nodes.push(Node {
            bytes: vec![0; count * size],
            count: count as u32,
            size: size as u32,
            align,
            fields: Vec::new(),
        });
        self.nodes[parent].fields.push((at as u32, Value::Block(child as u32)));
        child
    }

    /// An 8-byte reference at `at` of node `n`: the key's group and the key,
    /// or null (`0xffffffff` twice).
    fn reference(&mut self, n: usize, at: usize, key: Option<&TagKey>) {
        let node = &mut self.nodes[n];
        match key {
            Some(k) => {
                node.bytes[at..at + 4].copy_from_slice(&k.group.as_u32().to_le_bytes());
                node.bytes[at + 4..at + 8].fill(0);
                node.fields.push((at as u32 + 4, Value::Ref(k.clone())));
            }
            None => node.bytes[at..at + 8].fill(0xff),
        }
    }

    fn put(&mut self, n: usize, at: usize, w: &[u8]) {
        self.nodes[n].bytes[at..at + w.len()].copy_from_slice(w);
    }

    fn finish(mut self, key: TagKey) -> LooseTag {
        for n in &mut self.nodes {
            n.fields.sort_by_key(|f| f.0);
        }
        LooseTag {
            key,
            body: Body::Tree(LooseTree {
                region: Region::Metadata,
                format: Default::default(),
                nodes: self.nodes,
                raws: Vec::new(),
                losses: Vec::new(),
            }),
        }
    }
}

/// The globals sheet: `g` in Halo 2's `matg` layout (module docs).
pub fn matg_sheet(key: TagKey, g: &Globals<TagKey>) -> LooseTag {
    let mut sh = Sheet::new(s::MATG_SIZE);
    let n = sh.block(0, s::SOUNDS, g.sounds.len(), s::SOUND_SIZE, 16);
    for (i, k) in g.sounds.iter().enumerate() {
        sh.reference(n, i * s::SOUND_SIZE, k.as_ref());
    }
    let n = sh.block(0, GRENADES, g.grenades.len(), GRENADE_SIZE, 16);
    for (i, r) in g.grenades.iter().enumerate() {
        let e = i * GRENADE_SIZE;
        sh.put(n, e + GRENADE_MAXIMUM, &r.maximum.to_le_bytes());
        sh.reference(n, e + s::GRENADE_THROWING_EFFECT, r.throwing_effect.as_ref());
        sh.reference(n, e + GRENADE_EQUIPMENT, r.equipment.as_ref());
        sh.reference(n, e + GRENADE_PROJECTILE, r.projectile.as_ref());
    }
    if !g.multiplayer.is_empty() {
        let mp = sh.block(0, s::MULTIPLAYER, 1, s::MULTIPLAYER_SIZE, 8);
        let n = sh.block(mp, s::MULTIPLAYER_SOUNDS, g.multiplayer.len(), s::SOUND_SIZE, 4);
        for (i, k) in g.multiplayer.iter().enumerate() {
            sh.reference(n, i * s::SOUND_SIZE, k.as_ref());
        }
    }
    if let Some(f) = &g.falling {
        let n = sh.block(0, s::FALLING, 1, s::FALLING_SIZE, 4);
        sh.put(n, s::HARMFUL_FALL, &f.harmful[0].to_le_bytes());
        sh.put(n, s::HARMFUL_FALL + 4, &f.harmful[1].to_le_bytes());
        sh.put(n, s::MAXIMUM_FALL, &f.maximum.to_le_bytes());
        for (k, at) in f.damage.iter().zip(s::FALLING_DAMAGE) {
            sh.reference(n, at, k.as_ref());
        }
    }
    sh.finish(key)
}

/// A unit HUD's sheet: `cues` as Halo 2's `hudg` sound cues, each sound in
/// the Spartan's and the Elite's slot.
pub fn hudg_sheet(key: TagKey, cues: &[Cue<TagKey>]) -> LooseTag {
    let mut sh = Sheet::new(s::HUDG_SIZE);
    let n = sh.block(0, s::SOUND_CUES, cues.len(), s::SOUND_CUE_SIZE, 4);
    for (i, c) in cues.iter().enumerate() {
        let e = i * s::SOUND_CUE_SIZE;
        sh.reference(n, e + s::CUE_SPARTAN, c.sound.as_ref());
        sh.put(n, e + s::CUE_LATCHED, &c.latched.to_le_bytes());
        sh.put(n, e + s::CUE_SCALE, &c.scale.to_le_bytes());
        sh.reference(n, e + s::CUE_ELITE, c.sound.as_ref());
    }
    sh.finish(key)
}

// ---- into the store ----

fn named(map: &str, tag: impl std::fmt::Display, why: impl std::fmt::Display) -> Error {
    Error::Convert {
        map: map.into(),
        tag: tag.to_string(),
        why: why.to_string(),
    }
}

/// The key the asset stage stores a Halo 1 sound or looping sound under.
fn sound_key(h1: &H1Map, id: h1_map::TagId) -> Result<TagKey> {
    let t = h1.tag(id)?;
    let g = t.group.0.to_be_bytes();
    if !matches!(&g, b"snd!" | b"lsnd") {
        return Err(Error::WrongGroup(t.group.to_string(), *b"snd!"));
    }
    Ok(key::key(FourCC(g), &t.name)?)
}

fn read_block<'a>(h1: &'a H1Map) -> impl FnMut(h1_map::Block, usize) -> Result<Vec<u8>> + 'a {
    move |b, size| Ok(h1.block(b, size)?.to_vec())
}

/// Converts the globals of `h1` and every unit HUD's warning sounds into
/// sheets (module docs) and puts them, and the tags the globals sheet
/// names that the object converter builds, into `store` as `source`.
/// A failure is recorded for the map and returned; the level does not
/// need the sheets, so it is not refused.
pub fn to_store(
    h1: &H1Map,
    base: &Base,
    templates: &mut dyn Templates,
    store: &mut Store,
    source: &Source,
) -> Result<Report> {
    let stem = source.stem.as_str();
    let matg = h1
        .tags()
        .iter()
        .find(|t| t.group == Group::new(b"matg"))
        .ok_or_else(|| named(stem, "globals", "the map holds no globals (matg)"))?;
    let sheet_key = key::key(FourCC(*b"matg"), &matg.name)?;
    let fail = |store: &mut Store, k: &TagKey, e: Error| -> Error {
        let _ = store.record_error(stem, k, &e.to_string());
        named(stem, k, e)
    };
    let globals = match read_globals(h1.tag_data(matg)?, &mut read_block(h1)) {
        Ok(g) => g,
        Err(e) => return Err(fail(store, &sheet_key, e)),
    };
    // The tags the object converter builds: grenades and falling damage.
    let mut conv = Converter::new(h1, base);
    let built = (|| -> Result<_> {
        let tag = |id: h1_map::TagId| -> Result<&Tag> { Ok(h1.tag(id)?) };
        let mut grenades = Vec::new();
        for g in &globals.grenades {
            grenades.push(Grenade {
                maximum: g.maximum,
                throwing_effect: g.throwing_effect.map(|id| conv.effect(tag(id)?)).transpose()?,
                equipment: g.equipment.map(|id| conv.object(tag(id)?)).transpose()?,
                projectile: g.projectile.map(|id| conv.object(tag(id)?)).transpose()?,
            });
        }
        let falling = match &globals.falling {
            Some(f) => {
                let mut damage = [None; 6];
                for (slot, id) in damage.iter_mut().zip(f.damage) {
                    *slot = id.map(|id| conv.damage(id)).transpose()?;
                }
                Some(Falling {
                    harmful: f.harmful,
                    maximum: f.maximum,
                    damage,
                })
            }
            None => None,
        };
        Ok((grenades, falling))
    })();
    let (grenades, falling) = match built {
        Ok(b) => b,
        Err(e) => return Err(fail(store, &sheet_key, e)),
    };
    let tree = std::mem::take(&mut conv.tree);
    let keys = tree_keys(&tree)?;
    let local = |id: Option<TagId>| -> Result<Option<TagKey>> {
        id.map(|id| {
            local_index(id)
                .and_then(|k| keys.get(k).cloned())
                .ok_or_else(|| Error::Invalid(format!("{id:?} is not a converted tag of the globals")))
        })
        .transpose()
    };
    let sounds = |ids: &[Option<h1_map::TagId>]| -> Result<Vec<Option<TagKey>>> {
        ids.iter().map(|id| id.map(|id| sound_key(h1, id)).transpose()).collect()
    };
    let keyed = (|| -> Result<Globals<TagKey>> {
        Ok(Globals {
            sounds: sounds(&globals.sounds)?,
            grenades: grenades
                .iter()
                .map(|g| {
                    Ok(Grenade {
                        maximum: g.maximum,
                        throwing_effect: local(g.throwing_effect)?,
                        equipment: local(g.equipment)?,
                        projectile: local(g.projectile)?,
                    })
                })
                .collect::<Result<_>>()?,
            multiplayer: sounds(&globals.multiplayer)?,
            falling: match &falling {
                Some(f) => {
                    let mut damage: [Option<TagKey>; 6] = Default::default();
                    for (slot, id) in damage.iter_mut().zip(f.damage) {
                        *slot = local(id)?;
                    }
                    Some(Falling {
                        harmful: f.harmful,
                        maximum: f.maximum,
                        damage,
                    })
                }
                None => None,
            },
        })
    })();
    let keyed = match keyed {
        Ok(k) => k,
        Err(e) => return Err(fail(store, &sheet_key, e)),
    };
    let mut report = put_tree(h1, base, templates, store, source, &[], &[], Some(&matg.name), tree)?;
    let sheet = matg_sheet(sheet_key, &keyed);
    put_loose(h1, base, templates, store, source, &matg.name, &sheet, &mut report)?;
    // Each unit HUD's warning sounds.
    for unhi in h1.tags().iter().filter(|t| t.group == Group::new(b"unhi")) {
        let k = key::key(FourCC(*b"hudg"), &unhi.name)?;
        let cues = h1
            .tag_data(unhi)
            .map_err(Error::from)
            .and_then(|b| read_cues(b, &mut read_block(h1)))
            .and_then(|cues| {
                cues.into_iter()
                    .map(|c| {
                        Ok(Cue {
                            sound: c.sound.map(|id| sound_key(h1, id)).transpose()?,
                            latched: c.latched,
                            scale: c.scale,
                        })
                    })
                    .collect::<Result<Vec<_>>>()
            });
        let cues = match cues {
            Ok(c) => c,
            Err(e) => return Err(fail(store, &k, e)),
        };
        put_loose(h1, base, templates, store, source, &unhi.name, &hudg_sheet(k, &cues), &mut report)?;
    }
    Ok(report)
}

#[cfg(test)]
#[path = "globals_sheet_tests.rs"]
mod tests;
