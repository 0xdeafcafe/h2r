//! The lighting ray's hit: the 0x38-byte collision result `0x0014af40`
//! fills (its structure hit `0x0014ac60`, its object hit `0x0014a8e0`,
//! [`super::object`]) and the samplers read (`0x000d1e10`, `0x000d1d70`,
//! `0x000d16d0`, [`super::sample`]). One layout, named once, for the
//! writers and the readers.
//!
//! | Offset | Structure hit | Object hit |
//! |---|---|---|
//! | `+0x00` | the cluster | |
//! | `+0x04` | the instance, -1 for none | |
//! | `+0x08` | -1 | the object |
//! | `+0x0c` | | the render model's datum |
//! | `+0x10` | | the collision model's datum |
//! | `+0x14` | | the render model's section, 0xff when the permutation has none |
//! | `+0x18` | 0 | -1 |
//! | `+0x1c` | | the region |
//! | `+0x20` | the section's part | the section's part |
//! | `+0x24` | the triangle's first index | the triangle's first index |
//! | `+0x28` | the triangle | the triangle |
//! | `+0x2c` | | the last corner's node |
//! | `+0x30`, `+0x34` | the weights towards the second and third corners | the same |

/// Every hit field, by offset.
pub const CLUSTER: u32 = 0x00;
pub const INSTANCE: u32 = 0x04;
pub const OBJECT: u32 = 0x08;
pub const RENDER_MODEL: u32 = 0x0c;
pub const COLLISION_MODEL: u32 = 0x10;
pub const SECTION: u32 = 0x14;
pub const SURFACE: u32 = 0x18;
pub const REGION: u32 = 0x1c;
pub const PART: u32 = 0x20;
pub const FIRST_INDEX: u32 = 0x24;
pub const TRIANGLE: u32 = 0x28;
pub const NODE: u32 = 0x2c;
pub const TOWARDS_V1: u32 = 0x30;
pub const TOWARDS_V2: u32 = 0x34;
/// The hit's size.
pub const LEN: u32 = 0x38;

const NONE: u32 = u32::MAX;

/// `-1` as none.
fn some(word: u32) -> Option<u32> {
    (word != NONE).then_some(word)
}

/// The words of a hit the samplers read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// `+0`: the cluster of a structure hit.
    pub cluster: u32,
    /// `+4`: the structure's instance, `None` for a cluster's own geometry.
    pub instance: Option<u32>,
    /// `+8`: the object, `None` for a structure hit.
    pub object: Option<u32>,
    /// `+0xc`: the render model's datum of an object hit.
    pub render_model: u32,
    /// `+0x14`: the render model's section, `None` when unresolved.
    pub section: Option<u32>,
    /// `+0x20`: the part (mesh) of the section.
    pub part: u32,
    /// `+0x28`: the triangle.
    pub triangle: u32,
    /// `+0x30`, `+0x34`: the barycentric weights towards the second and
    /// third corners.
    pub u: f32,
    pub v: f32,
}

impl Hit {
    /// The hit at `at`, read through `word` (a 32-bit read at an address).
    pub fn read<E>(at: u32, mut word: impl FnMut(u32) -> Result<u32, E>) -> Result<Self, E> {
        let mut field = |offset: u32| word(at.wrapping_add(offset));
        Ok(Self {
            cluster: field(CLUSTER)?,
            instance: some(field(INSTANCE)?),
            object: some(field(OBJECT)?),
            render_model: field(RENDER_MODEL)?,
            section: some(field(SECTION)?),
            part: field(PART)?,
            triangle: field(TRIANGLE)?,
            u: f32::from_bits(field(TOWARDS_V1)?),
            v: f32::from_bits(field(TOWARDS_V2)?),
        })
    }

    /// A hit on the structure (`+8` -1): a cluster's or an instance's
    /// geometry.
    pub fn on_structure(&self) -> bool {
        self.object.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn words(at: u32, fields: &[(u32, u32)]) -> HashMap<u32, u32> {
        fields.iter().map(|&(o, w)| (at + o, w)).collect()
    }

    #[test]
    fn a_structure_hit_reads_its_cluster_instance_and_triangle() {
        let at = 0x0010_0000;
        let mem = words(
            at,
            &[
                (CLUSTER, 7),
                (INSTANCE, NONE),
                (OBJECT, NONE),
                (RENDER_MODEL, NONE),
                (SECTION, NONE),
                (PART, 2),
                (TRIANGLE, 41),
                (TOWARDS_V1, 0.25f32.to_bits()),
                (TOWARDS_V2, 0.5f32.to_bits()),
            ],
        );
        let hit = Hit::read(at, |a| Ok::<_, ()>(mem.get(&a).copied().unwrap_or(0))).unwrap();
        assert!(hit.on_structure());
        assert_eq!(hit.cluster, 7);
        assert_eq!(hit.instance, None);
        assert_eq!(hit.section, None);
        assert_eq!((hit.part, hit.triangle), (2, 41));
        assert_eq!((hit.u, hit.v), (0.25, 0.5));
    }

    #[test]
    fn an_object_hit_names_its_object_model_and_section() {
        let at = 0x0020_0000;
        let mem = words(at, &[(INSTANCE, NONE), (OBJECT, 0xe123_0004), (RENDER_MODEL, 0xe456_0009), (SECTION, 3)]);
        let hit = Hit::read(at, |a| Ok::<_, ()>(mem.get(&a).copied().unwrap_or(0))).unwrap();
        assert!(!hit.on_structure());
        assert_eq!(hit.object, Some(0xe123_0004));
        assert_eq!(hit.render_model, 0xe456_0009);
        assert_eq!(hit.section, Some(3));
    }

    #[test]
    fn a_read_that_faults_stops_the_hit() {
        let at = 0x0030_0000;
        let read = Hit::read(at, |a| if a == at + TRIANGLE { Err(a) } else { Ok(0) });
        assert_eq!(read, Err(at + TRIANGLE));
    }

    #[test]
    fn the_fields_fit_the_hit() {
        for o in [CLUSTER, INSTANCE, OBJECT, RENDER_MODEL, COLLISION_MODEL, SECTION, SURFACE, REGION, PART, FIRST_INDEX, TRIANGLE, NODE, TOWARDS_V1, TOWARDS_V2] {
            assert!(o + 4 <= LEN, "{o:#x}");
        }
    }
}
