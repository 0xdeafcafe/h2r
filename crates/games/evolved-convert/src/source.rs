//! Parser-independent bridge for the decoded source fields. The eventual
//! `evolved-tags::Struct` implementation is supplied when that crate lands.

use crate::{Bsp, MaterialSoup};

/// The subset of the promised parser's `Struct` accessors used here.
pub trait Fields: Sized {
    fn block(&self, name: &str) -> Option<&[Self]>;
    fn structure(&self, name: &str) -> Option<&Self>;
    fn integer(&self, name: &str) -> Option<i64>;
    fn flags(&self, name: &str) -> Option<u64>;
    fn point3(&self, name: &str) -> Option<[f32; 3]>;
    fn reference_path(&self, name: &str) -> Option<&str>;
}

fn index<T: Fields>(s: &T, name: &str) -> Result<usize, String> {
    s.integer(name)
        .and_then(|n| usize::try_from(n).ok())
        .ok_or_else(|| format!("missing or negative {name}"))
}

/// Convert an invented or decoded single-cluster BSP's uncompressed raw
/// triangle-list meshes. Other layouts are refused until they are decoded;
/// this does not treat render triangles as source collision.
pub fn from_fields<T: Fields>(name: &str, root: &T) -> Result<Bsp, String> {
    let clusters = root.block("clusters").ok_or("missing clusters")?;
    if clusters.len() != 1 {
        return Err("only one source cluster is supported".into());
    }
    let mesh_index = index(&clusters[0], "mesh index")?;
    let render = root
        .structure("render geometry")
        .ok_or("missing render geometry")?;
    let meshes = render.block("meshes").ok_or("missing meshes")?;
    let mesh = meshes
        .get(mesh_index)
        .ok_or("cluster mesh index out of range")?;
    let temporary = render
        .block("per mesh temporary")
        .ok_or("missing per mesh temporary")?;
    let raw = temporary.get(mesh_index).ok_or("missing mesh raw data")?;
    // Definition's per_mesh_raw_data_flags bit 1 is triangle lists.
    if raw.flags("flags").ok_or("missing raw index flags")? & 2 == 0 {
        return Err("raw indices are not triangle lists".into());
    }
    let vertices = raw.block("raw vertices").ok_or("missing raw vertices")?;
    let positions: Vec<_> = vertices
        .iter()
        .map(|v| v.point3("position").ok_or("missing vertex position"))
        .collect::<Result<_, _>>()?;
    let words = raw.block("raw indices").ok_or("missing raw indices")?;
    let dwords = raw.block("raw indices32").ok_or("missing raw indices32")?;
    if !words.is_empty() && !dwords.is_empty() {
        return Err("both index widths are present".into());
    }
    let (indices, field) = if dwords.is_empty() {
        (words, "word")
    } else {
        (dwords, "dword")
    };
    let indices: Vec<_> = indices
        .iter()
        .map(|i| index(i, field))
        .collect::<Result<_, _>>()?;
    let materials = root.block("materials").ok_or("missing materials")?;
    let mut soups: Vec<MaterialSoup> = Vec::new();
    for part in mesh.block("parts").ok_or("missing mesh parts")? {
        let material = index(part, "render method index")?;
        let source = materials
            .get(material)
            .ok_or("part material out of range")?;
        let start = index(part, "index start")?;
        let count = index(part, "index count")?;
        if count % 3 != 0 {
            return Err("part index count is not triangular".into());
        }
        let end = start
            .checked_add(count)
            .ok_or("part index range overflow")?;
        let run = indices
            .get(start..end)
            .ok_or("part index range out of bounds")?;
        let mut triangles = Vec::with_capacity(count / 3);
        for tri in run.chunks_exact(3) {
            let point = |i: usize| {
                positions
                    .get(i)
                    .copied()
                    .ok_or("vertex index out of bounds")
            };
            triangles.push([point(tri[0])?, point(tri[1])?, point(tri[2])?]);
        }
        let material_index = u16::try_from(material).map_err(|_| "material index past u16")?;
        if let Some(soup) = soups
            .iter_mut()
            .find(|s| s.material_index == material_index)
        {
            soup.triangles.extend(triangles);
            continue;
        }
        soups.push(MaterialSoup {
            material: source
                .reference_path("render method")
                .ok_or("missing render method reference")?
                .into(),
            material_index,
            triangles,
        });
    }
    Ok(Bsp {
        name: name.into(),
        materials: soups,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[derive(Default)]
    struct Fake {
        blocks: BTreeMap<&'static str, Vec<Fake>>,
        structs: BTreeMap<&'static str, Fake>,
        ints: BTreeMap<&'static str, i64>,
        flags: BTreeMap<&'static str, u64>,
        points: BTreeMap<&'static str, [f32; 3]>,
        refs: BTreeMap<&'static str, &'static str>,
    }
    impl Fields for Fake {
        fn block(&self, n: &str) -> Option<&[Self]> {
            self.blocks.get(n).map(Vec::as_slice)
        }
        fn structure(&self, n: &str) -> Option<&Self> {
            self.structs.get(n)
        }
        fn integer(&self, n: &str) -> Option<i64> {
            self.ints.get(n).copied()
        }
        fn flags(&self, n: &str) -> Option<u64> {
            self.flags.get(n).copied()
        }
        fn point3(&self, n: &str) -> Option<[f32; 3]> {
            self.points.get(n).copied()
        }
        fn reference_path(&self, n: &str) -> Option<&str> {
            self.refs.get(n).copied()
        }
    }
    fn integer(name: &'static str, n: i64) -> Fake {
        Fake {
            ints: [(name, n)].into(),
            ..Fake::default()
        }
    }
    #[test]
    fn invented_fields_convert_and_invalid_indices_are_refused() {
        let part = Fake {
            ints: [
                ("render method index", 0),
                ("index start", 0),
                ("index count", 3),
            ]
            .into(),
            ..Fake::default()
        };
        let mesh = Fake {
            blocks: [("parts", vec![part])].into(),
            ..Fake::default()
        };
        let vertices = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]]
            .into_iter()
            .map(|p| Fake {
                points: [("position", p)].into(),
                ..Fake::default()
            })
            .collect();
        let raw = Fake {
            flags: [("flags", 2)].into(),
            blocks: [
                ("raw vertices", vertices),
                (
                    "raw indices",
                    vec![integer("word", 0), integer("word", 1), integer("word", 2)],
                ),
                ("raw indices32", vec![]),
            ]
            .into(),
            ..Fake::default()
        };
        let render = Fake {
            blocks: [("meshes", vec![mesh]), ("per mesh temporary", vec![raw])].into(),
            ..Fake::default()
        };
        let material = Fake {
            refs: [("render method", "materials/floor")].into(),
            ..Fake::default()
        };
        let mut root = Fake {
            blocks: [
                ("clusters", vec![integer("mesh index", 0)]),
                ("materials", vec![material]),
            ]
            .into(),
            structs: [("render geometry", render)].into(),
            ..Fake::default()
        };
        let bsp = from_fields("invented", &root).unwrap();
        assert_eq!(bsp.materials[0].material, "materials/floor");
        assert_eq!(bsp.materials[0].triangles[0][2], [0., 1., 0.]);
        root.structs
            .get_mut("render geometry")
            .unwrap()
            .blocks
            .get_mut("per mesh temporary")
            .unwrap()[0]
            .blocks
            .get_mut("raw indices")
            .unwrap()[2]
            .ints
            .insert("word", 9);
        assert!(
            from_fields("invented", &root)
                .unwrap_err()
                .contains("out of bounds")
        );
    }
}
