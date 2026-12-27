//! A sky model of the game's as the parts the game draws of it.

use tags::defs::Record;
use tags::model_loose;
use tags::repo::{RawRes, TagKey, TagSource};

use crate::record::{block, int, key, names, read};
use crate::shape::{Point, Shape};
use crate::{Result, bad, of};

/// The kind of part the sky draws (`SKY_PART_KIND`): a transparent one.
const TRANSPARENT: u16 = 4;

/// A part of a sky model.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub section: u16,
    pub part: u16,
    pub shader: TagKey,
    /// Where the model has it.
    pub shape: Shape,
}

/// A sky model, its parts in the order they are drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    pub path: String,
    pub parts: Vec<Part>,
}

/// The sections a sky is drawn from: of each region its first permutation,
/// at the second highest detail.
fn sections(rec: &Record) -> Vec<u16> {
    let mut out: Vec<u16> = Vec::new();
    for region in block(rec, "regions") {
        let section = block(region, "permutations").first().map(|p| int(p, "lod4_section"));
        if let Some(section) = section.and_then(|s| u16::try_from(s).ok())
            && !out.contains(&section)
        {
            out.push(section);
        }
    }
    out
}

impl Model {
    /// The `mode` tag `path`.
    pub fn read(src: &mut dyn TagSource, path: &str) -> Result<Model> {
        let mode = key(b"mode", path);
        let rec = read(src, &mode)?;
        let materials = block(&rec, "materials");
        let mut fetch = |r: &RawRes| src.raw(r).map_err(|e| e.to_string());
        let mut parts = Vec::new();
        for section in sections(&rec) {
            let (geometry, vertices) =
                model_loose::section(&rec, usize::from(section), &mut fetch).map_err(of(&mode))?;
            let points: Vec<Point> = (0..vertices.positions.len())
                .map(|i| Point {
                    at: vertices.positions[i],
                    normal: vertices.normals.get(i).copied().unwrap_or([0.0, 0.0, 1.0]),
                    uv: vertices.texcoords.get(i).copied().unwrap_or_default(),
                })
                .collect();
            for (i, p) in geometry.parts.iter().enumerate() {
                let shader = materials.get(usize::from(p.material)).and_then(|m| names(m, "shader"));
                let Some(shader) = shader.filter(|_| p.kind == TRANSPARENT && p.index_count > 0) else { continue };
                let triangles = geometry.part_triangles(p).into_iter().map(|t| t.map(u32::from));
                let whole = Shape { points: points.clone(), triangles: triangles.collect() };
                if whole.triangles.iter().flatten().any(|&i| i as usize >= points.len()) {
                    return Err(bad(format!("{mode}: part {i} of section {section} names a point it has not")));
                }
                let shape = whole.only(whole.triangles.iter().copied());
                parts.push(Part { section, part: i as u16, shader, shape });
            }
        }
        Ok(Model { path: path.to_owned(), parts })
    }

    /// How near its nearest surface is to its own origin.
    pub fn nearest(&self) -> Option<f32> {
        self.parts.iter().filter_map(|p| p.shape.nearest()).reduce(f32::min)
    }
}
