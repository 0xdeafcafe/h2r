//! A level's modules as bytes. Cutting a level into pieces takes seconds, so
//! a caller keeps what came of it in its cache folder. They are the game's
//! own geometry, and belong nowhere else.

use std::collections::BTreeMap;

use crate::geom::{Transform, Vec2, Vec3};
use crate::group::Solid;
use crate::modules::{Across, Join, Module, ModuleId, Passage, Segment, Surface};
use crate::pieces::{Light, PieceFace, PieceId};
use crate::profile::Door;
use crate::role::Role;
use crate::structure::{Corner, Material, MaterialKind};

/// Raise it when a level would be cut into other modules: a change of
/// [`crate::Settings`], of a role's limits or of how modules are put
/// together. What was kept before is then read off the disc again.
pub const CUT: u32 = 1;

const MAGIC: &[u8; 8] = b"h2pieces";
const KINDS: [MaterialKind; 6] = [
    MaterialKind::Built,
    MaterialKind::Metal,
    MaterialKind::Natural,
    MaterialKind::Light,
    MaterialKind::Dressing,
    MaterialKind::Clear,
];
const LIGHTS: [Light; 4] = [Light::None, Light::Fixture, Light::Strip, Light::Panel];

/// What one level gives a style.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Kept {
    pub modules: Vec<Module>,
    /// The level's materials with the area of each and its texture's average
    /// colour, where that was read.
    pub materials: Vec<(Material, f32, Option<[u8; 3]>)>,
}

struct Writer(Vec<u8>);

impl Writer {
    fn whole(&mut self, n: u32) {
        self.0.extend(n.to_le_bytes());
    }

    fn count(&mut self, n: usize) {
        self.whole(u32::try_from(n).unwrap_or(u32::MAX));
    }

    fn floats(&mut self, list: &[f32]) {
        for x in list {
            self.0.extend(x.to_le_bytes());
        }
    }

    fn text(&mut self, s: &str) {
        self.count(s.len());
        self.0.extend(s.as_bytes());
    }

    /// The place of `one` in `all`.
    fn one_of<T: PartialEq>(&mut self, all: &[T], one: &T) {
        self.count(all.iter().position(|a| a == one).unwrap_or(all.len()));
    }

    fn material(&mut self, m: &Material) {
        self.text(&m.name);
        self.one_of(&KINDS, &m.kind);
        self.whole(u32::from(m.guessed));
    }

    fn transform(&mut self, t: &Transform) {
        self.whole(u32::from(t.mirror));
        self.floats(&t.turn);
        self.floats(&t.offset);
    }

    fn module(&mut self, m: &Module) {
        self.text(&m.id.0);
        self.text(&m.level);
        self.whole(m.bsp);
        self.one_of(&Role::ALL, &m.role);
        self.one_of(&Solid::ALL, &m.solid);
        self.count(m.surfaces.len());
        for s in &m.surfaces {
            self.text(s.piece.as_ref().map_or("", |p| &p.0));
            self.count(s.faces.start);
            self.count(s.faces.end);
        }
        self.count(m.materials.len());
        m.materials.iter().for_each(|m| self.material(m));
        self.count(m.faces.len());
        for f in &m.faces {
            for c in &f.corners {
                self.floats(&c.position);
                self.floats(&c.normal);
                self.floats(&c.uv);
            }
            self.whole(u32::from(f.material));
            self.whole(f.source);
        }
        self.floats(&m.bounds[0]);
        self.floats(&m.bounds[1]);
        self.floats(&[m.area]);
        self.count(m.joins.len());
        m.joins.iter().for_each(|j| self.join(j));
        self.whole(u32::from(m.door.is_some()));
        if let Some(d) = &m.door {
            self.floats(&d.sill);
            self.floats(&d.through);
            self.floats(&[d.size.width, d.size.height]);
        }
        self.one_of(&LIGHTS, &m.light);
        self.count(m.unlit.len());
        for (face, material) in &m.unlit {
            self.whole(*face);
            self.whole(u32::from(*material));
        }
        self.whole(u32::from(m.mirrors));
        self.transform(&m.placed);
        self.count(m.times);
    }

    fn join(&mut self, j: &Join) {
        match &j.across {
            Across::Module { id, at } => {
                self.whole(0);
                self.text(&id.0);
                self.transform(at);
            }
            Across::Ground => self.whole(1),
            Across::LeftOut => self.whole(2),
            Across::Open => self.whole(3),
        }
        self.count(j.segments.len());
        for s in &j.segments {
            self.floats(&s.ends[0]);
            self.floats(&s.ends[1]);
            self.floats(&s.uvs[0]);
            self.floats(&s.uvs[1]);
            self.floats(&s.normal);
            self.whole(u32::from(s.met.is_some()));
            self.floats(&s.met.unwrap_or_default());
            self.whole(u32::from(s.material));
        }
    }
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn whole(&mut self) -> Option<u32> {
        let (own, rest) = self.0.split_first_chunk::<4>()?;
        self.0 = rest;
        Some(u32::from_le_bytes(*own))
    }

    fn short(&mut self) -> Option<u16> {
        u16::try_from(self.whole()?).ok()
    }

    /// How many follow, each at least `least` bytes: a file that is cut
    /// short asks for no memory it has nothing to fill with.
    fn count(&mut self, least: usize) -> Option<usize> {
        let n = self.whole()? as usize;
        (n.checked_mul(least)? <= self.0.len()).then_some(n)
    }

    fn yes(&mut self) -> Option<bool> {
        self.whole().map(|n| n != 0)
    }

    fn floats<const N: usize>(&mut self) -> Option<[f32; N]> {
        let mut out = [0.0; N];
        for x in &mut out {
            *x = f32::from_bits(self.whole()?);
        }
        Some(out)
    }

    fn text(&mut self) -> Option<String> {
        let long = self.count(1)?;
        let (own, rest) = self.0.split_at_checked(long)?;
        self.0 = rest;
        String::from_utf8(own.to_vec()).ok()
    }

    fn one_of<T: Copy>(&mut self, all: &[T]) -> Option<T> {
        all.get(self.whole()? as usize).copied()
    }

    fn material(&mut self) -> Option<Material> {
        Some(Material {
            name: self.text()?,
            kind: self.one_of(&KINDS)?,
            guessed: self.yes()?,
        })
    }

    fn transform(&mut self) -> Option<Transform> {
        Some(Transform {
            mirror: self.yes()?,
            turn: self.floats()?,
            offset: self.floats()?,
        })
    }

    fn face(&mut self) -> Option<PieceFace> {
        let mut corners = [Corner::default(); 3];
        for c in &mut corners {
            let position: Vec3 = self.floats()?;
            let normal: Vec3 = self.floats()?;
            let uv: Vec2 = self.floats()?;
            *c = Corner {
                position,
                normal,
                uv,
            };
        }
        Some(PieceFace {
            corners,
            material: self.short()?,
            source: self.whole()?,
        })
    }

    fn join(&mut self) -> Option<Join> {
        let across = match self.whole()? {
            0 => Across::Module {
                id: ModuleId(self.text()?),
                at: self.transform()?,
            },
            1 => Across::Ground,
            2 => Across::LeftOut,
            3 => Across::Open,
            _ => return None,
        };
        let count = self.count(4)?;
        let mut segments = Vec::with_capacity(count);
        for _ in 0..count {
            let ends = [self.floats()?, self.floats()?];
            let uvs = [self.floats()?, self.floats()?];
            let normal = self.floats()?;
            let has_met = self.yes()?;
            let met: Vec3 = self.floats()?;
            segments.push(Segment {
                ends,
                uvs,
                normal,
                met: has_met.then_some(met),
                material: self.short()?,
            });
        }
        Some(Join::new(segments, across))
    }

    fn module(&mut self) -> Option<Module> {
        let id = ModuleId(self.text()?);
        let level = self.text()?;
        let bsp = self.whole()?;
        let role = self.one_of(&Role::ALL)?;
        let solid = self.one_of(&Solid::ALL)?;
        let count = self.count(12)?;
        let mut surfaces = Vec::with_capacity(count);
        for _ in 0..count {
            let piece = Some(self.text()?).filter(|p| !p.is_empty()).map(PieceId);
            let (from, to) = (self.whole()? as usize, self.whole()? as usize);
            surfaces.push(Surface {
                piece,
                faces: from..to,
            });
        }
        let count = self.count(12)?;
        let materials: Vec<Material> = (0..count).map(|_| self.material()).collect::<Option<_>>()?;
        let count = self.count(4)?;
        let faces: Vec<PieceFace> = (0..count).map(|_| self.face()).collect::<Option<_>>()?;
        let is_there = |m: u16| usize::from(m) < materials.len();
        if materials.is_empty() || !faces.iter().all(|f| is_there(f.material)) {
            return None;
        }
        let bounds = [self.floats()?, self.floats()?];
        let [area] = self.floats()?;
        let count = self.count(8)?;
        let joins: Vec<Join> = (0..count).map(|_| self.join()).collect::<Option<_>>()?;
        if !joins.iter().flat_map(|j| &j.segments).all(|s| is_there(s.material)) {
            return None;
        }
        let door = if self.yes()? {
            let (sill, through) = (self.floats()?, self.floats()?);
            let [width, height] = self.floats()?;
            Some(Passage {
                sill,
                through,
                size: Door { width, height },
            })
        } else {
            None
        };
        let light = self.one_of(&LIGHTS)?;
        let count = self.count(8)?;
        let mut unlit = BTreeMap::new();
        for _ in 0..count {
            let (face, material) = (self.whole()?, self.short()?);
            if !is_there(material) {
                return None;
            }
            unlit.insert(face, material);
        }
        Some(Module {
            id,
            level,
            bsp,
            role,
            solid,
            surfaces,
            faces,
            materials,
            bounds,
            area,
            joins,
            door,
            light,
            unlit,
            mirrors: self.yes()?,
            placed: self.transform()?,
            times: self.whole()? as usize,
            // Told again with the rest of the style's.
            kind: 0,
        })
    }
}

impl Kept {
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Writer(MAGIC.to_vec());
        out.whole(CUT);
        out.count(self.materials.len());
        for (m, area, colour) in &self.materials {
            out.material(m);
            out.floats(&[*area]);
            out.whole(colour.map_or(0, |[r, g, b]| u32::from_le_bytes([r, g, b, 1])));
        }
        out.count(self.modules.len());
        self.modules.iter().for_each(|m| out.module(m));
        out.0
    }

    /// `None` for anything but what this very version wrote, whole.
    pub fn from_bytes(bytes: &[u8]) -> Option<Kept> {
        let mut rest = Reader(bytes.strip_prefix(MAGIC)?);
        if rest.whole()? != CUT {
            return None;
        }
        let count = rest.count(20)?;
        let mut materials = Vec::with_capacity(count);
        for _ in 0..count {
            let material = rest.material()?;
            let [area] = rest.floats()?;
            let [r, g, b, has] = rest.whole()?.to_le_bytes();
            materials.push((material, area, (has == 1).then_some([r, g, b])));
        }
        let count = rest.count(4)?;
        let modules: Vec<Module> = (0..count).map(|_| rest.module()).collect::<Option<_>>()?;
        rest.0.is_empty().then_some(Kept { modules, materials })
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{STONE, STYLE, Sketch};
    use crate::pieces::Library;

    fn kept() -> (Library, Kept) {
        let mut sketch = Sketch::new();
        sketch.room([0.0, 8.0], [0.0, 6.0], [0.0, 4.0]);
        sketch.floor([8.0, 12.0], [0.0, 6.0], 0.0, STONE);
        let library = Library::read(&STYLE, &[sketch.structure], &Default::default()).unwrap();
        let materials = library.materials.iter();
        let kept = Kept {
            modules: library.modules.clone(),
            materials: materials.map(|(m, area)| (m.clone(), *area, Some([1, 2, 3]))).collect(),
        };
        (library, kept)
    }

    #[test]
    fn what_was_kept_comes_back_as_it_was() {
        let (library, kept) = kept();
        assert!(!library.modules.is_empty());
        let back = Kept::from_bytes(&kept.to_bytes()).expect("it reads");
        let again = Library::of_modules(&STYLE, vec![back]);
        assert_eq!(again.modules, library.modules);
        assert_eq!(again.kinds, library.kinds);
        assert_eq!(again.turns, library.turns);
        assert_eq!(again.materials, library.materials);
        let id = &library.modules[0].id;
        assert_eq!(again.module(id), library.module(id));
    }

    #[test]
    fn a_file_cut_short_or_of_another_version_is_none() {
        let bytes = kept().1.to_bytes();
        for long in [0, 8, 12, bytes.len() / 2, bytes.len() - 1] {
            assert_eq!(Kept::from_bytes(&bytes[..long]), None, "{long}");
        }
        let mut other = bytes.clone();
        other[8] ^= 0xff;
        assert_eq!(Kept::from_bytes(&other), None);
        let longer: Vec<u8> = bytes.iter().copied().chain([0]).collect();
        assert_eq!(Kept::from_bytes(&longer), None);
    }
}
