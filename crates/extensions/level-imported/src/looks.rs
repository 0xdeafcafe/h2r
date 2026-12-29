//! Which of a BSP's materials another game's crate draws, by the group of
//! their shader tags alone.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;

use h1_render::look::H1Look;
use h3_render::world::H3Look;
use map::TagId;
use native_render::world::{LightmapKey, Owner, World};
use tags_material::{Drawn, ShaderLibrary};

/// The parts of a material that draws which are left out of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Left {
    /// The game's name and the material's group, `halo 1 senv` or `halo 3`.
    pub family: String,
    pub material: u16,
    pub parts: usize,
    pub why: String,
}

impl fmt::Display for Left {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { family, material, parts, why } = self;
        write!(f, "{family} material {material} leaves {parts} parts undrawn: {why}")
    }
}

/// The materials of a BSP that other games' crates draw.
#[derive(Default)]
pub struct Looks {
    /// Those whose shader tag is one of Halo 1's nine groups and that have a
    /// part their look draws.
    pub h1: HashMap<u16, H1Look>,
    /// Those whose shader tag is a stored Halo 3 shader (group `rmsh`) and
    /// that have a part the family draws.
    pub h3: HashMap<u16, H3Look>,
    /// The parts of both that draw in the world pass. Halo 3's see-through
    /// parts draw in the sorted pass and are not among them.
    pub parts: HashSet<(Owner, u32)>,
    /// The materials none of whose parts draw, by the reason.
    pub refused: BTreeMap<String, Vec<u16>>,
    pub left: Vec<Left>,
}

impl Looks {
    pub fn is_empty(&self) -> bool {
        self.h1.is_empty() && self.h3.is_empty()
    }

    /// Takes in material `material` of `world`, whose shader is `shader`, when
    /// it is another game's: false when it is Halo 2's. `page_ready` says
    /// whether a part's lightmap page decoded.
    pub fn take(
        &mut self,
        lib: &ShaderLibrary,
        shader: TagId,
        material: u16,
        world: &World,
        page_ready: &dyn Fn(LightmapKey) -> Result<(), String>,
    ) -> bool {
        // A Halo 1 shader tag (docs/engine/native-render/h1-shaders.md): its
        // look is the family's, never a translated program. A cluster part
        // draws through the look in the world pass (`h1_render::world::install`).
        if let Ok(Drawn::Halo1 { group, tag }) = lib.drawn(shader) {
            let look = h1_render::look::placeholder(group, tag, h1_render::look::Origin::World, false);
            let fits = world.draws.iter().filter(|d| d.material == material).map(|d| {
                let fit = match d.owner {
                    Owner::Instance(_) => Err("a placement of a halo 1 material stays on the guest".to_owned()),
                    Owner::Cluster(_) if !has_streams(d.inputs) => Err(NO_STREAMS.to_owned()),
                    Owner::Cluster(_) => d.lightmap.map_or(Ok(()), page_ready),
                };
                (Some((d.owner, d.part)), fit)
            });
            let fits: Vec<_> = fits.collect();
            if self.fit(&format!("halo 1 {}", group.name()), material, fits) {
                self.h1.insert(material, look);
            }
            return true;
        }
        // A stored Halo 3 shader (docs/games/h3/materials.md, "In the world
        // pass"): its maps are the BSP's texture pack's and its lighting the
        // BSP's Halo 3 bundle, both beside the map.
        let Some(look) = H3Look::read(lib, shader) else {
            return false;
        };
        let Ok(look) = look else {
            self.refused.entry("halo 3 shader: its root does not read".into()).or_default().push(material);
            return true;
        };
        // Its opaque parts draw in the world pass, its transparent ones in the
        // sorted pass.
        let opaque = world.draws.iter().filter(|d| d.material == material).map(|d| (d.owner, d.part, d.inputs, false));
        let sorted = world.transparents.iter().filter(|t| t.material == material).map(|t| (t.owner, t.part, t.inputs, true));
        let fits = opaque.chain(sorted).map(|(owner, part, inputs, sorted)| {
            let fit = match owner {
                Owner::Instance(_) => Err("a placement of a halo 3 material stays undrawn".to_owned()),
                Owner::Cluster(_) if !has_streams(inputs) => Err(NO_STREAMS.to_owned()),
                Owner::Cluster(_) => Ok(()),
            };
            ((!sorted).then_some((owner, part)), fit)
        });
        let fits: Vec<_> = fits.collect();
        if self.fit("halo 3", material, fits) {
            self.h3.insert(material, look);
        }
        true
    }

    /// Takes the parts of `material` that fit, each named when it draws in the
    /// world pass, and says why the others do not. False when none does.
    fn fit(&mut self, family: &str, material: u16, parts: Vec<(Option<(Owner, u32)>, Result<(), String>)>) -> bool {
        let mut any = false;
        let mut reasons = BTreeMap::<String, usize>::new();
        for (part, fit) in parts {
            match fit {
                Ok(()) => {
                    self.parts.extend(part);
                    any = true;
                }
                Err(why) => *reasons.entry(why).or_default() += 1,
            }
        }
        if any {
            let left = reasons.into_iter().map(|(why, parts)| Left { family: family.to_owned(), material, parts, why });
            self.left.extend(left);
            return true;
        }
        for why in reasons.into_keys() {
            self.refused.entry(format!("{family}: {why}")).or_default().push(material);
        }
        false
    }
}

const NO_STREAMS: &str = "a part has no positions or texture coordinates";

/// Whether a part's section has the positions and texture coordinates every
/// look reads (`v0` and `v1`, `native_render::world::WorldDraw::inputs`).
const fn has_streams(inputs: u16) -> bool {
    inputs & 0b11 == 0b11
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: (Owner, u32) = (Owner::Cluster(0), 0);
    const B: (Owner, u32) = (Owner::Instance(0), 1);

    /// A material draws when one of its parts does, and the rest are named. A
    /// see-through part counts, and is no part of the world pass.
    #[test]
    fn a_material_with_a_part_that_fits_draws_and_names_the_rest() {
        let mut looks = Looks::default();
        let why = "a placement of a halo 3 material stays undrawn";
        assert!(looks.fit("halo 3", 4, vec![(Some(A), Ok(())), (Some(B), Err(why.into()))]));
        assert_eq!(looks.parts, HashSet::from([A]));
        assert_eq!(looks.left[0].to_string(), format!("halo 3 material 4 leaves 1 parts undrawn: {why}"));
        assert!(looks.refused.is_empty());

        assert!(looks.fit("halo 3", 5, vec![(None, Ok(()))]));
        assert_eq!(looks.parts, HashSet::from([A]), "a see-through part draws in the sorted pass");
    }

    #[test]
    fn a_material_with_no_part_that_fits_is_refused_by_the_reason() {
        let mut looks = Looks::default();
        let none = |part| vec![(Some(part), Err(NO_STREAMS.to_owned()))];
        assert!(!looks.fit("halo 3", 4, none(A)));
        assert!(!looks.fit("halo 3", 9, none(B)));
        assert_eq!(looks.refused, BTreeMap::from([(format!("halo 3: {NO_STREAMS}"), vec![4, 9])]));
        assert!(looks.left.is_empty() && looks.parts.is_empty());
    }
}
