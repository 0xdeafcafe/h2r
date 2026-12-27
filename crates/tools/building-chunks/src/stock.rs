//! A style's structures, cut out and closed, as bytes: finding them on the
//! disc takes far longer than building from them, so a caller keeps them in
//! its cache folder. They are the game's own geometry, and belong nowhere
//! else.

use building_kit::geom::{Transform, Vec2, Vec3};
use building_kit::{Corner, Material, MaterialKind};
use serde::{Deserialize, Serialize};
use structure_pack::{Joint, Recipe};

use crate::mass::{Mass, Palette, Skin};
use crate::source::Source;

/// Raise it when a structure would be found, cut out, closed or set down
/// differently: here, in `structure-pack` or in `level-read`. What was kept
/// before is then read off the disc again.
pub const CUTTER: u32 = 8;

const MAGIC: &[u8; 8] = b"h2chunks";
/// Of a skin with no object.
const NONE: u32 = u32::MAX;

/// What [`Styled`](crate::Styled) is made from, and what a report says of it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stock {
    pub sources: Vec<Source>,
    pub materials: Vec<Material>,
    /// By material, its texture's average.
    pub colours: Vec<Option<[u8; 3]>>,
    pub notes: Vec<String>,
}

/// All of it but the faces and edges.
#[derive(Serialize, Deserialize)]
struct Head {
    materials: Vec<(String, MaterialKind, bool)>,
    colours: Vec<Option<[u8; 3]>>,
    notes: Vec<String>,
    sources: Vec<Row>,
}

#[derive(Serialize, Deserialize)]
struct Row {
    recipe: Recipe,
    levels: Vec<String>,
    moved: Transform,
    front: Vec2,
    buried: f32,
    hangs: bool,
    cliff: bool,
    plinth: f32,
    backdrop: bool,
    unlit: usize,
    joints: Vec<Joint>,
    objects: u32,
    /// How many faces, open edges and edges of the foot follow.
    counts: [usize; 3],
}

/// Bytes read from the front on.
struct Bytes<'a>(&'a [u8]);

impl Bytes<'_> {
    fn four(&mut self) -> Option<[u8; 4]> {
        let (own, rest) = self.0.split_first_chunk::<4>()?;
        self.0 = rest;
        Some(*own)
    }

    fn whole(&mut self) -> Option<u32> {
        self.four().map(u32::from_le_bytes)
    }

    fn floats<const N: usize>(&mut self) -> Option<[f32; N]> {
        let mut out = [0.0; N];
        for x in &mut out {
            *x = f32::from_le_bytes(self.four()?);
        }
        Some(out)
    }

    fn edges(&mut self, count: usize) -> Option<Vec<[Vec3; 2]>> {
        let one = |_| {
            let [a, b, c, d, e, f] = self.floats::<6>()?;
            Some([[a, b, c], [d, e, f]])
        };
        (0..count).map(one).collect()
    }

    fn skin(&mut self) -> Option<Skin> {
        let mut corners = [Corner::default(); 3];
        for corner in &mut corners {
            let [a, b, c, d, e, f, u, v] = self.floats::<8>()?;
            *corner = Corner {
                position: [a, b, c],
                normal: [d, e, f],
                uv: [u, v],
            };
        }
        let material = u16::try_from(self.whole()?).ok()?;
        let object = Some(self.whole()?).filter(|o| *o != NONE);
        Some(Skin {
            corners,
            material,
            object,
        })
    }
}

impl Stock {
    /// Adds what was read of another level. A structure both levels have is
    /// kept once.
    pub fn add(&mut self, other: Stock) {
        let mut palette = Palette::default();
        for material in &self.materials {
            palette.id(material);
        }
        let ids: Vec<u16> = other.materials.iter().map(|m| palette.id(m)).collect();
        self.materials = palette.materials;
        self.colours.resize(self.materials.len(), None);
        for (id, colour) in ids.iter().zip(other.colours) {
            let own = &mut self.colours[usize::from(*id)];
            *own = own.or(colour);
        }
        self.notes.extend(other.notes);
        for mut source in other.sources {
            for skin in &mut source.mass.skins {
                skin.material = ids[usize::from(skin.material)];
            }
            match self.sources.iter_mut().find(|s| s.is_twin(&source)) {
                Some(twin) => {
                    for level in source.levels {
                        if !twin.levels.contains(&level) {
                            twin.levels.push(level);
                        }
                    }
                }
                None => self.sources.push(source),
            }
        }
    }

    /// The structures with these keys alone, of the same materials.
    #[must_use]
    pub fn pick(&self, keys: &[String]) -> Stock {
        let is_named = |s: &&Source| keys.contains(&s.key);
        Stock {
            sources: self.sources.iter().filter(is_named).cloned().collect(),
            materials: self.materials.clone(),
            colours: self.colours.clone(),
            notes: Vec::new(),
        }
    }

    /// `None` when its names cannot be written.
    pub fn to_bytes(&self) -> Option<Vec<u8>> {
        let row = |s: &Source| Row {
            recipe: s.recipe.clone(),
            levels: s.levels.clone(),
            moved: s.moved,
            front: s.front,
            buried: s.buried,
            hangs: s.hangs,
            cliff: s.cliff,
            plinth: s.plinth,
            backdrop: s.backdrop,
            unlit: s.unlit,
            joints: s.joints.clone(),
            objects: s.mass.objects,
            counts: [s.mass.skins.len(), s.mass.open.len(), s.mass.foot.len()],
        };
        let materials = self.materials.iter();
        let head = Head {
            materials: materials
                .map(|m| (m.name.clone(), m.kind, m.guessed))
                .collect(),
            colours: self.colours.clone(),
            notes: self.notes.clone(),
            sources: self.sources.iter().map(row).collect(),
        };
        let head = serde_yaml_ng::to_string(&head).ok()?;
        let mut out = MAGIC.to_vec();
        out.extend(CUTTER.to_le_bytes());
        out.extend(u32::try_from(head.len()).ok()?.to_le_bytes());
        out.extend(head.as_bytes());
        let floats = |out: &mut Vec<u8>, list: &[f32]| {
            list.iter().for_each(|x| out.extend(x.to_le_bytes()));
        };
        for s in &self.sources {
            for skin in &s.mass.skins {
                for c in &skin.corners {
                    floats(&mut out, &c.position);
                    floats(&mut out, &c.normal);
                    floats(&mut out, &c.uv);
                }
                out.extend(u32::from(skin.material).to_le_bytes());
                out.extend(skin.object.unwrap_or(NONE).to_le_bytes());
            }
            for [a, b] in s.mass.open.iter().chain(&s.mass.foot) {
                floats(&mut out, a);
                floats(&mut out, b);
            }
        }
        Some(out)
    }

    /// `None` for anything but what this very version wrote.
    pub fn from_bytes(bytes: &[u8]) -> Option<Stock> {
        let mut rest = Bytes(bytes.strip_prefix(MAGIC)?);
        if rest.whole()? != CUTTER {
            return None;
        }
        let long = rest.whole()? as usize;
        let (head, faces) = rest.0.split_at_checked(long)?;
        let head: Head = serde_yaml_ng::from_str(std::str::from_utf8(head).ok()?).ok()?;
        let mut rest = Bytes(faces);
        let mut sources = Vec::with_capacity(head.sources.len());
        for row in head.sources {
            let [skins, open, foot] = row.counts;
            let mass = Mass {
                skins: (0..skins).map(|_| rest.skin()).collect::<Option<_>>()?,
                open: rest.edges(open)?,
                foot: rest.edges(foot)?,
                objects: row.objects,
            };
            let known = |s: &Skin| usize::from(s.material) < head.materials.len();
            if !mass.skins.iter().all(known) {
                return None;
            }
            sources.push(Source {
                key: row.recipe.key.clone(),
                name: row.recipe.name.clone(),
                recipe: row.recipe,
                levels: row.levels,
                mass,
                moved: row.moved,
                front: row.front,
                buried: row.buried,
                hangs: row.hangs,
                cliff: row.cliff,
                plinth: row.plinth,
                backdrop: row.backdrop,
                unlit: row.unlit,
                joints: row.joints,
            });
        }
        let materials = head.materials.into_iter();
        rest.0.is_empty().then(|| Stock {
            sources,
            materials: materials
                .map(|(name, kind, guessed)| Material {
                    name,
                    kind,
                    guessed,
                })
                .collect(),
            colours: head.colours,
            notes: head.notes,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{comb, hall, source};

    fn stock(level: &str, name: &str, sources: Vec<Source>) -> Stock {
        let named = sources.into_iter().map(|s| Source {
            levels: vec![level.into()],
            ..s
        });
        Stock {
            sources: named.collect(),
            materials: vec![Material::new(name, false)],
            colours: vec![Some([1, 2, 3])],
            notes: vec![format!("{level} read")],
        }
    }

    #[test]
    fn what_is_kept_comes_back_as_it_was() {
        let mut one = source("hall-1", hall(3));
        one.mass.skins[3].object = Some(4);
        one.plinth = 1.7;
        one.mass.open = vec![[[0.1, 0.2, 0.3], [1.0 / 3.0, 5.0, 6.0]]];
        one.joints = structure_pack::joint::of(
            &[
                [[0.0, 0.0, 0.0], [0.0, 0.0, 2.0]],
                [[0.0, 0.0, 2.0], [0.0, 2.0, 2.0]],
                [[0.0, 2.0, 2.0], [0.0, 2.0, 0.0]],
            ],
            [1.0, 0.0, 0.0],
        )
        .into_iter()
        .collect();
        assert_eq!(one.joints.len(), 1);
        let kept = stock("invented", "stone_wall", vec![one, source("comb", comb())]);
        let bytes = kept.to_bytes().unwrap();
        assert_eq!(Stock::from_bytes(&bytes).as_ref(), Some(&kept));
        // Cut short, or of another version, it is read off the disc again.
        assert_eq!(Stock::from_bytes(&bytes[..bytes.len() - 1]), None);
        let mut other = bytes.clone();
        other[MAGIC.len()] += 1;
        assert_eq!(Stock::from_bytes(&other), None);
        assert_eq!(Stock::from_bytes(b"nothing"), None);
    }

    #[test]
    fn a_structure_two_levels_have_is_kept_once() {
        let mut all = stock("one", "stone_wall", vec![source("hall-1", hall(3))]);
        let more = vec![source("hall-2", hall(3)), source("comb", comb())];
        all.add(stock("two", "metal_trim", more));
        let keys: Vec<&str> = all.sources.iter().map(|s| s.key.as_str()).collect();
        assert_eq!(keys, ["hall-1", "comb"]);
        assert_eq!(all.sources[0].levels, ["one", "two"]);
        assert_eq!(all.sources[1].mass.skins[0].material, 1);
        assert_eq!((all.materials.len(), all.colours.len()), (2, 2));
        assert_eq!(all.notes.len(), 2);

        let comb = all.pick(&["comb".into(), "hall-9".into()]);
        assert_eq!(comb.sources, all.sources[1..]);
        assert_eq!(comb.materials, all.materials);
    }
}
