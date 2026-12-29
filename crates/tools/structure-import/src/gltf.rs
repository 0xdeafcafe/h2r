//! A `.glb` or `.gltf` read as a [`Scene`]
//! (docs/apps/studio/structure-import.md, "What goes in").
//!
//! The default scene's node tree is walked (every scene's roots when the
//! file names no default); each node's world matrix moves its mesh's
//! positions, and its inverse transpose the normals. A mirroring matrix
//! flips the triangles' winding so they still face the same way. Triangle
//! lists, strips and fans are read; compressed and sparse data is refused.
//! A node with no mesh, and a mesh with no triangles (points, lines, no
//! primitives, no positions), is left out with a note, and a file of
//! nothing else is [`Error::NoTriangles`].

use std::collections::HashMap;
use std::path::{Component, Path};

use serde_json::Value;

use crate::scene::{Material, Mesh, Picture, Scene, Triangle, Up};
use crate::{Error, Result, picture};

mod pack;
mod skin;

pub use pack::{pack, settings};
pub(crate) use pack::{inputs, pack_with_inputs};
pub use skin::{Follows, Joint, Skin, read_skinned};

/// A 4 by 4 matrix, `m[row][column]`.
type M4 = [[f64; 4]; 4];

const IDENTITY: M4 = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];

/// How deep a node tree may go before it is taken for a cycle.
const MAX_DEPTH: usize = 256;

fn read_err(message: impl Into<String>) -> Error {
    Error::Read(message.into())
}

fn array<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value.get(key).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

fn uint(value: &Value, key: &str) -> Option<usize> {
    value.get(key).and_then(Value::as_u64).map(|n| n as usize)
}

/// Reads the `.glb` or `.gltf` file `bytes`; `dir` is the folder the files
/// it names (buffers, pictures) are read from.
pub fn read(bytes: &[u8], dir: Option<&Path>) -> Result<Scene> {
    read_whole(bytes, dir).map(|(scene, _)| scene)
}

/// [`read`], and whether the file stands alone: it names no file beside
/// it, every buffer and picture being in its binary chunk or a `data:`
/// uri, so its bytes by themselves read back to the same scene.
pub fn read_whole(bytes: &[u8], dir: Option<&Path>) -> Result<(Scene, bool)> {
    read_as(bytes, dir, |_, _| Ok(())).map(|(scene, alone, ())| (scene, alone))
}

/// The file `bytes`, whether it stands alone, and what `more` reads of it:
/// it is given the document and the node each mesh of the scene is of.
fn read_as<T>(bytes: &[u8], dir: Option<&Path>, more: impl FnOnce(&Doc<'_>, &mut Taken) -> Result<T>) -> Result<(Scene, bool, T)> {
    let (json, bin) = split(bytes)?;
    let alone = ["buffers", "images"].iter().all(|key| {
        array(&json, key)
            .iter()
            .all(|v| v.get("uri").and_then(Value::as_str).is_none_or(|uri| uri.starts_with("data:")))
    });
    let mut notes = Vec::new();
    check_extensions(&json, &mut notes)?;
    let doc = Doc {
        buffers: load_buffers(&json, bin, dir)?,
        json: &json,
        dir,
    };
    let materials = doc.materials(&mut notes);
    let mut meshes: Vec<(Mesh, usize)> = Vec::new();
    let mut left = Left::default();
    for root in doc.roots() {
        doc.walk(root, &IDENTITY, 0, &mut meshes, &mut notes, &mut left)?;
    }
    if left.count > 0 && meshes.iter().all(|(m, _)| m.triangles.is_empty()) {
        return Err(Error::NoTriangles {
            file: "the file".to_owned(),
            left_out: left.count,
            unit: "objects",
        });
    }
    if let Some(note) = left.note() {
        notes.push(note);
    }
    let (meshes, nodes) = meshes.into_iter().unzip();
    let mut taken = Taken { meshes, nodes, notes };
    let more = more(&doc, &mut taken)?;
    let scene = Scene {
        up: Up::Y,
        metres: Some(1.0),
        materials,
        meshes: taken.meshes,
        notes: taken.notes,
    };
    scene.check().map_err(Error::Read)?;
    Ok((scene, alone, more))
}

/// The meshes read so far, before they are a scene.
struct Taken {
    meshes: Vec<Mesh>,
    /// The node each is of.
    nodes: Vec<usize>,
    notes: Vec<String>,
}

/// The JSON document and a GLB's binary chunk.
fn split(bytes: &[u8]) -> Result<(Value, Option<Vec<u8>>)> {
    if !bytes.starts_with(b"glTF") {
        let json = serde_json::from_slice(bytes).map_err(|e| read_err(format!("not glTF JSON: {e}")))?;
        return Ok((json, None));
    }
    let word = |at: usize| -> Result<usize> {
        bytes
            .get(at..at + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
            .ok_or_else(|| read_err("the .glb is cut short"))
    };
    if word(4)? != 2 {
        return Err(Error::Unsupported("a .glb that is not glTF 2".to_owned()));
    }
    let (mut json, mut bin) = (None, None);
    let mut at = 12;
    while at < bytes.len() {
        let (len, kind) = (word(at)?, word(at + 4)?);
        let data = bytes
            .get(at + 8..at + 8 + len)
            .ok_or_else(|| read_err("a .glb chunk is cut short"))?;
        match kind {
            0x4E4F_534A if json.is_none() => json = Some(data),
            0x004E_4942 if bin.is_none() => bin = Some(data.to_vec()),
            _ => {}
        }
        at += 8 + len.div_ceil(4) * 4;
    }
    let json = json.ok_or_else(|| read_err("the .glb has no JSON chunk"))?;
    let json = serde_json::from_slice(json).map_err(|e| read_err(format!("not glTF JSON: {e}")))?;
    Ok((json, bin))
}

/// Refuses a required extension; notes the others the file uses.
fn check_extensions(json: &Value, notes: &mut Vec<String>) -> Result<()> {
    if let Some(name) = array(json, "extensionsRequired").iter().filter_map(Value::as_str).next() {
        let hint = if name.contains("draco") || name.contains("meshopt") || name.contains("quantiz") {
            "; export without compression"
        } else {
            ""
        };
        return Err(Error::Unsupported(format!("the glTF extension {name}, which the file requires{hint}")));
    }
    for name in array(json, "extensionsUsed").iter().filter_map(Value::as_str) {
        notes.push(format!("the glTF extension {name} is used and ignored"));
    }
    Ok(())
}

fn load_buffers(json: &Value, mut bin: Option<Vec<u8>>, dir: Option<&Path>) -> Result<Vec<Vec<u8>>> {
    let mut buffers = Vec::new();
    for (i, buffer) in array(json, "buffers").iter().enumerate() {
        let data = match buffer.get("uri").and_then(Value::as_str) {
            None if i == 0 => bin
                .take()
                .ok_or_else(|| read_err("buffer 0 has no uri and the file has no binary chunk"))?,
            None => return Err(read_err(format!("buffer {i} has no uri"))),
            Some(uri) => load_uri(uri, dir, &format!("buffer {i}"))?,
        };
        buffers.push(data);
    }
    Ok(buffers)
}

/// The bytes a uri names: a base64 `data:` uri, or a file beside the
/// document (a plain relative path; one that climbs out is refused).
fn load_uri(uri: &str, dir: Option<&Path>, what: &str) -> Result<Vec<u8>> {
    if let Some(rest) = uri.strip_prefix("data:") {
        let (_, data) = rest
            .split_once(";base64,")
            .ok_or_else(|| read_err(format!("{what}: only base64 data uris are supported")))?;
        return base64(data).ok_or_else(|| read_err(format!("{what}: bad base64")));
    }
    let decoded = percent_decode(uri);
    let relative = Path::new(&decoded);
    if relative
        .components()
        .any(|c| !matches!(c, Component::Normal(_) | Component::CurDir))
    {
        return Err(read_err(format!("{what}: {uri:?} must be a plain relative file")));
    }
    let dir = dir.ok_or_else(|| read_err(format!("{what}: {uri:?} has no folder to read from")))?;
    let path = dir.join(relative);
    hostfs::read(&path).map_err(|e| read_err(format!("{what}: {}: {e}", path.display())))
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        if bytes[i] == b'%'
            && let (Some(hi), Some(lo)) = (bytes.get(i + 1).and_then(|&b| hex(b)), bytes.get(i + 2).and_then(|&b| hex(b)))
        {
            out.push((hi * 16 + lo) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut bits, mut have) = (0u32, 0);
    for c in text.bytes().filter(|&c| c != b'=') {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        bits = bits << 6 | u32::from(v);
        have += 6;
        if have >= 8 {
            have -= 8;
            out.push((bits >> have) as u8);
            bits &= (1 << have) - 1;
        }
    }
    Some(out)
}

/// One triangle-list primitive, in the scene's space.
struct Prim {
    positions: Vec<[f32; 3]>,
    normals: Option<Vec<[f32; 3]>>,
    uvs: Option<Vec<[f32; 2]>>,
    indices: Vec<u32>,
    material: Option<u32>,
}

/// The objects of a file that give no mesh.
#[derive(Default)]
struct Left {
    /// Every one: a mesh without triangles, and a leaf node without a mesh.
    count: usize,
    /// The names of the leaf nodes without a mesh, in the file's order.
    bare: Vec<String>,
}

impl Left {
    /// The names the note spells out.
    const NAMED: usize = 5;

    /// One line for the leaf nodes without a mesh: Blender writes a curve
    /// with no surface, and an empty, as such a node.
    fn note(&self) -> Option<String> {
        if self.bare.is_empty() {
            return None;
        }
        let mut names = self.bare.iter().take(Self::NAMED).cloned().collect::<Vec<_>>().join(", ");
        if self.bare.len() > Self::NAMED {
            names.push_str(&format!(" and {} more", self.bare.len() - Self::NAMED));
        }
        Some(format!(
            "{} objects with no mesh left out (a curve with no surface, an empty, a camera or a light): {names}",
            self.bare.len()
        ))
    }
}

/// What a primitive gives: triangles, or the reason it gives none.
enum Read {
    Prim(Prim),
    Skip(String),
}

/// A triangle strip as a triangle list: each index after the first two
/// closes a triangle with the two before it, the winding alternating.
fn strip(indices: &[u32]) -> Vec<u32> {
    let mut out = Vec::new();
    for (k, w) in indices.windows(3).enumerate() {
        if k % 2 == 0 {
            out.extend([w[0], w[1], w[2]]);
        } else {
            out.extend([w[1], w[0], w[2]]);
        }
    }
    out
}

/// A triangle fan as a triangle list: every pair after the first index
/// closes a triangle with it.
fn fan(indices: &[u32]) -> Vec<u32> {
    let Some((&first, rest)) = indices.split_first() else {
        return Vec::new();
    };
    rest.windows(2).flat_map(|w| [first, w[0], w[1]]).collect()
}

struct Doc<'a> {
    json: &'a Value,
    buffers: Vec<Vec<u8>>,
    dir: Option<&'a Path>,
}

impl Doc<'_> {
    /// The nodes the walk starts from.
    fn roots(&self) -> Vec<usize> {
        let scenes = array(self.json, "scenes");
        let nodes_of = |scene: &Value| -> Vec<usize> {
            array(scene, "nodes")
                .iter()
                .filter_map(Value::as_u64)
                .map(|n| n as usize)
                .collect()
        };
        if let Some(scene) = uint(self.json, "scene").and_then(|i| scenes.get(i)) {
            return nodes_of(scene);
        }
        if !scenes.is_empty() {
            return scenes.iter().flat_map(nodes_of).collect();
        }
        let nodes = array(self.json, "nodes");
        let children: Vec<usize> = nodes.iter().flat_map(nodes_of_children).collect();
        (0..nodes.len()).filter(|i| !children.contains(i)).collect()
    }

    /// Walks node `index` and its children. `left` takes the objects that
    /// give no mesh: a mesh without triangles, and a leaf without a mesh
    /// (a curve with no surface, an empty, a camera, a light).
    fn walk(
        &self,
        index: usize,
        parent: &M4,
        depth: usize,
        out: &mut Vec<(Mesh, usize)>,
        notes: &mut Vec<String>,
        left: &mut Left,
    ) -> Result<()> {
        if depth > MAX_DEPTH {
            return Err(read_err("the node tree is too deep (a cycle?)"));
        }
        let node = array(self.json, "nodes")
            .get(index)
            .ok_or_else(|| read_err(format!("node {index} does not exist")))?;
        let world = mul(parent, &local(node));
        if let Some(mesh) = uint(node, "mesh") {
            let name = node
                .get("name")
                .and_then(Value::as_str)
                .filter(|n| !n.is_empty())
                .or_else(|| {
                    array(self.json, "meshes")
                        .get(mesh)
                        .and_then(|m| m.get("name"))
                        .and_then(Value::as_str)
                })
                .unwrap_or("")
                .to_owned();
            match self.mesh(mesh, &world, name, notes)? {
                Some(mesh) => out.push((mesh, index)),
                None => left.count += 1,
            }
        } else if nodes_of_children(node).is_empty() {
            left.count += 1;
            let name = node.get("name").and_then(Value::as_str).filter(|n| !n.is_empty());
            left.bare.push(name.map_or_else(|| format!("node {index}"), str::to_owned));
        }
        for child in nodes_of_children(node) {
            self.walk(child, &world, depth + 1, out, notes, left)?;
        }
        Ok(())
    }

    /// Mesh `index`'s primitives joined into one mesh, moved by `world`.
    fn mesh(&self, index: usize, world: &M4, name: String, notes: &mut Vec<String>) -> Result<Option<Mesh>> {
        let mesh = array(self.json, "meshes")
            .get(index)
            .ok_or_else(|| read_err(format!("mesh {index} does not exist")))?;
        let (normal_matrix, det) = normal_matrix(world);
        let mut prims = Vec::new();
        let mut skipped: Vec<String> = Vec::new();
        if array(mesh, "primitives").is_empty() {
            skipped.push("no primitives".to_owned());
        }
        for (k, p) in array(mesh, "primitives").iter().enumerate() {
            let at = format!("mesh {index} primitive {k}");
            let read = self.primitive(p, &at, notes)?;
            let mut prim = match read {
                Read::Prim(prim) => prim,
                Read::Skip(why) => {
                    if !skipped.contains(&why) {
                        skipped.push(why);
                    }
                    continue;
                }
            };
            for v in &mut prim.positions {
                *v = transform_point(world, *v);
            }
            if let Some(normals) = &mut prim.normals {
                for n in normals.iter_mut() {
                    *n = transform_normal(&normal_matrix, *n);
                }
            }
            if det < 0.0 {
                for t in prim.indices.chunks_exact_mut(3) {
                    t.swap(1, 2);
                }
            }
            prims.push(prim);
        }
        if prims.is_empty() {
            notes.push(format!("mesh {index} ({name}): {}, no triangles: left out", skipped.join(", ")));
            return Ok(None);
        }
        if !skipped.is_empty() {
            notes.push(format!("mesh {index} ({name}): {} left out", skipped.join(", ")));
        }
        let any_normals = prims.iter().any(|p| p.normals.is_some());
        let any_uvs = prims.iter().any(|p| p.uvs.is_some());
        if any_normals && prims.iter().any(|p| p.normals.is_none()) {
            notes.push(format!("mesh {index} ({name}): some primitives have no normals; the faces' own are used"));
        }
        if any_uvs && prims.iter().any(|p| p.uvs.is_none()) {
            notes.push(format!("mesh {index} ({name}): some primitives have no texture coordinates; zero is used"));
        }
        let mut out = Mesh {
            name,
            object: None,
            positions: Vec::new(),
            normals: Vec::new(),
            uvs: Vec::new(),
            triangles: Vec::new(),
        };
        for p in prims {
            let base = out.positions.len() as u32;
            if any_normals {
                let normals = p.normals.clone().unwrap_or_else(|| geometric_normals(&p.positions, &p.indices));
                out.normals.extend(normals);
            }
            if any_uvs {
                match &p.uvs {
                    Some(uvs) => out.uvs.extend_from_slice(uvs),
                    None => out.uvs.extend(std::iter::repeat_n([0.0, 0.0], p.positions.len())),
                }
            }
            out.positions.extend_from_slice(&p.positions);
            out.triangles.extend(p.indices.chunks_exact(3).map(|t| Triangle {
                vertices: [base + t[0], base + t[1], base + t[2]],
                material: p.material,
            }));
        }
        Ok(Some(out))
    }

    fn primitive(&self, p: &Value, at: &str, notes: &mut Vec<String>) -> Result<Read> {
        let mode = uint(p, "mode").unwrap_or(4);
        match mode {
            0 => return Ok(Read::Skip("points".to_owned())),
            1..=3 => return Ok(Read::Skip("lines".to_owned())),
            4..=6 => {}
            _ => return Ok(Read::Skip(format!("mode {mode}"))),
        }
        let attributes = p.get("attributes").unwrap_or(&Value::Null);
        let Some(position) = uint(attributes, "POSITION") else {
            return Ok(Read::Skip("no positions".to_owned()));
        };
        let positions: Vec<[f32; 3]> = self
            .accessor(position, 3, &[FLOAT])?
            .chunks_exact(3)
            .map(|c| [c[0] as f32, c[1] as f32, c[2] as f32])
            .collect();
        let count = positions.len();
        let mut normals = None;
        if let Some(i) = uint(attributes, "NORMAL") {
            if self.is_sparse(i) {
                notes.push(format!("{at}: sparse normals; skipped"));
            } else {
                let n: Vec<[f32; 3]> = self
                    .accessor(i, 3, &[FLOAT])?
                    .chunks_exact(3)
                    .map(|c| [c[0] as f32, c[1] as f32, c[2] as f32])
                    .collect();
                if n.len() != count {
                    return Err(read_err(format!("{at}: {} normals for {count} positions", n.len())));
                }
                normals = Some(n);
            }
        }
        let mut uvs = None;
        if let Some(i) = uint(attributes, "TEXCOORD_0") {
            if self.is_sparse(i) {
                notes.push(format!("{at}: sparse texture coordinates; skipped"));
            } else {
                let t: Vec<[f32; 2]> = self
                    .accessor(i, 2, &[FLOAT, U8, U16])?
                    .chunks_exact(2)
                    .map(|c| [c[0] as f32, c[1] as f32])
                    .collect();
                if t.len() != count {
                    return Err(read_err(format!("{at}: {} texture coordinates for {count} positions", t.len())));
                }
                uvs = Some(t);
            }
        }
        let mut indices: Vec<u32> = match uint(p, "indices") {
            Some(i) => self.accessor(i, 1, &[U8, U16, U32])?.iter().map(|&v| v as u32).collect(),
            None => (0..count as u32).collect(),
        };
        if let Some(&bad) = indices.iter().find(|&&i| i as usize >= count) {
            return Err(read_err(format!("{at}: index {bad} of {count} positions")));
        }
        match mode {
            5 => indices = strip(&indices),
            6 => indices = fan(&indices),
            _ => {}
        }
        if indices.len() % 3 != 0 {
            notes.push(format!("{at}: {} indices are not whole triangles; the rest is dropped", indices.len()));
            indices.truncate(indices.len() / 3 * 3);
        }
        Ok(Read::Prim(Prim {
            positions,
            normals,
            uvs,
            indices,
            material: uint(p, "material").map(|m| m as u32),
        }))
    }

    fn is_sparse(&self, index: usize) -> bool {
        array(self.json, "accessors")
            .get(index)
            .is_some_and(|a| a.get("sparse").is_some())
    }

    /// An accessor's elements, `ncomp` numbers each, as numbers: floats as
    /// they are, normalised integers scaled to 0..1 (or -1..1), others raw.
    fn accessor(&self, index: usize, ncomp: usize, allowed: &[u64]) -> Result<Vec<f64>> {
        let at = format!("accessor {index}");
        let a = array(self.json, "accessors")
            .get(index)
            .ok_or_else(|| read_err(format!("{at} does not exist")))?;
        if a.get("sparse").is_some() {
            return Err(Error::Unsupported(format!("{at}: a sparse accessor; export without sparse accessors")));
        }
        let want = match ncomp {
            1 => "SCALAR",
            2 => "VEC2",
            3 => "VEC3",
            4 => "VEC4",
            _ => "MAT4",
        };
        if a.get("type").and_then(Value::as_str) != Some(want) {
            return Err(read_err(format!("{at} is not {want}")));
        }
        let kind = a.get("componentType").and_then(Value::as_u64).unwrap_or(0);
        if !allowed.contains(&kind) {
            return Err(read_err(format!("{at}: component type {kind} is not allowed here")));
        }
        let size = match kind {
            I8 | U8 => 1,
            I16 | U16 => 2,
            _ => 4,
        };
        let normalized = a.get("normalized").and_then(Value::as_bool) == Some(true);
        let count = uint(a, "count").unwrap_or(0);
        if count > MAX_COUNT {
            return Err(read_err(format!("{at}: {count} elements")));
        }
        let Some(view_index) = uint(a, "bufferView") else {
            return Ok(vec![0.0; count.saturating_mul(ncomp)]);
        };
        let view = array(self.json, "bufferViews")
            .get(view_index)
            .ok_or_else(|| read_err(format!("{at}: buffer view {view_index} does not exist")))?;
        let element = ncomp * size;
        let stride = match uint(view, "byteStride") {
            None | Some(0) => element,
            Some(s) if s >= element => s,
            _ => return Err(read_err(format!("{at}: the stride is smaller than an element"))),
        };
        let buffer = self
            .buffers
            .get(uint(view, "buffer").unwrap_or(0))
            .ok_or_else(|| read_err(format!("{at}: the buffer does not exist")))?;
        let start = uint(view, "byteOffset").unwrap_or(0).saturating_add(uint(a, "byteOffset").unwrap_or(0));
        let mut out = Vec::with_capacity(count.min(buffer.len()).saturating_mul(ncomp));
        for i in 0..count {
            let from = start.saturating_add(i.saturating_mul(stride));
            let bytes = from
                .checked_add(element)
                .and_then(|to| buffer.get(from..to))
                .ok_or_else(|| read_err(format!("{at} reads past its buffer")))?;
            for c in 0..ncomp {
                let b = &bytes[c * size..(c + 1) * size];
                out.push(match kind {
                    I8 => scale(f64::from(b[0] as i8), 127.0, normalized),
                    U8 => scale(f64::from(b[0]), 255.0, normalized),
                    I16 => scale(f64::from(i16::from_le_bytes([b[0], b[1]])), 32767.0, normalized),
                    U16 => scale(f64::from(u16::from_le_bytes([b[0], b[1]])), 65535.0, normalized),
                    U32 => f64::from(u32::from_le_bytes([b[0], b[1], b[2], b[3]])),
                    _ => f64::from(f32::from_le_bytes([b[0], b[1], b[2], b[3]])),
                });
            }
        }
        if !out.iter().all(|v| v.is_finite()) {
            return Err(read_err(format!("{at}: values must be finite")));
        }
        Ok(out)
    }

    /// Every material in order, with its base colour picture. A picture
    /// that cannot be read is a note.
    fn materials(&self, notes: &mut Vec<String>) -> Vec<Material> {
        let mut images: HashMap<usize, Option<Picture>> = HashMap::new();
        let mut out = Vec::new();
        for (i, m) in array(self.json, "materials").iter().enumerate() {
            let name = match m.get("name").and_then(Value::as_str) {
                Some(n) if !n.is_empty() => n.to_owned(),
                _ => format!("material_{i}"),
            };
            let pbr = m.get("pbrMetallicRoughness").unwrap_or(&Value::Null);
            let mut colour = [1.0f32; 4];
            if let Some(f) = pbr.get("baseColorFactor").and_then(Value::as_array)
                && f.len() == 4
                && f.iter().all(Value::is_number)
            {
                for (c, v) in colour.iter_mut().zip(f) {
                    *c = v.as_f64().unwrap_or(1.0) as f32;
                }
            }
            let mut picture = None;
            if let Some(t) = pbr.get("baseColorTexture").and_then(|t| uint(t, "index")) {
                let source = array(self.json, "textures").get(t).and_then(|t| uint(t, "source"));
                match source {
                    Some(image) => {
                        let decoded = images.entry(image).or_insert_with(|| match self.image(image) {
                            Ok(p) => Some(p),
                            Err(e) => {
                                notes.push(format!("image {image}: {e}"));
                                None
                            }
                        });
                        picture = decoded.clone();
                    }
                    None => notes.push(format!("material {i} ({name}): texture {t} has no source image")),
                }
            }
            out.push(Material {
                name,
                colour,
                picture,
                two_sided: m.get("doubleSided").and_then(Value::as_bool) == Some(true),
                cut_out: m.get("alphaMode").and_then(Value::as_str) == Some("MASK"),
            });
        }
        out
    }

    fn image(&self, index: usize) -> Result<Picture> {
        let image = array(self.json, "images")
            .get(index)
            .ok_or_else(|| read_err(format!("image {index} does not exist")))?;
        let uri = image.get("uri").and_then(Value::as_str);
        let name = match image.get("name").and_then(Value::as_str) {
            Some(n) if !n.is_empty() => n.to_owned(),
            _ => uri
                .filter(|u| !u.starts_with("data:"))
                .and_then(|u| Path::new(u).file_stem())
                .and_then(|s| s.to_str())
                .map_or_else(|| format!("image_{index}"), str::to_owned),
        };
        let bytes = if let Some(view) = uint(image, "bufferView") {
            let view = array(self.json, "bufferViews")
                .get(view)
                .ok_or_else(|| read_err(format!("image {index}: its buffer view does not exist")))?;
            let buffer = self
                .buffers
                .get(uint(view, "buffer").unwrap_or(0))
                .ok_or_else(|| read_err(format!("image {index}: its buffer does not exist")))?;
            let from = uint(view, "byteOffset").unwrap_or(0);
            let len = uint(view, "byteLength").unwrap_or(0);
            from.checked_add(len)
                .and_then(|to| buffer.get(from..to))
                .ok_or_else(|| read_err(format!("image {index} reads past its buffer")))?
                .to_vec()
        } else if let Some(uri) = uri {
            load_uri(uri, self.dir, &format!("image {index}"))?
        } else {
            return Err(read_err(format!("image {index} has no uri or buffer view")));
        };
        picture::decode(&bytes, &name)
    }
}

/// The most elements an accessor may name, before a buffer is looked at.
const MAX_COUNT: usize = 1 << 28;

const I8: u64 = 5120;
const U8: u64 = 5121;
const I16: u64 = 5122;
const U16: u64 = 5123;
const U32: u64 = 5125;
const FLOAT: u64 = 5126;

fn scale(v: f64, max: f64, normalized: bool) -> f64 {
    if normalized { (v / max).max(-1.0) } else { v }
}

fn nodes_of_children(node: &Value) -> Vec<usize> {
    array(node, "children")
        .iter()
        .filter_map(Value::as_u64)
        .map(|n| n as usize)
        .collect()
}

fn numbers<const N: usize>(value: Option<&Value>, default: [f64; N]) -> [f64; N] {
    let Some(a) = value.and_then(Value::as_array) else {
        return default;
    };
    if a.len() != N || !a.iter().all(Value::is_number) {
        return default;
    }
    let mut out = default;
    for (o, v) in out.iter_mut().zip(a) {
        *o = v.as_f64().unwrap_or(0.0);
    }
    out
}

/// A node's own matrix: `matrix`, else translation, rotation and scale.
fn local(node: &Value) -> M4 {
    let m = numbers::<16>(node.get("matrix"), [f64::NAN; 16]);
    if m.iter().all(|v| v.is_finite()) {
        let mut out = IDENTITY;
        for (r, row) in out.iter_mut().enumerate() {
            for (c, v) in row.iter_mut().enumerate() {
                *v = m[c * 4 + r];
            }
        }
        return out;
    }
    let t = numbers(node.get("translation"), [0.0; 3]);
    let s = numbers(node.get("scale"), [1.0; 3]);
    let q = numbers(node.get("rotation"), [0.0, 0.0, 0.0, 1.0]);
    let len = q.iter().map(|v| v * v).sum::<f64>().sqrt();
    let [x, y, z, w] = if len > 0.0 { q.map(|v| v / len) } else { [0.0, 0.0, 0.0, 1.0] };
    let r = [
        [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y - z * w), 2.0 * (x * z + y * w)],
        [2.0 * (x * y + z * w), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z - x * w)],
        [2.0 * (x * z - y * w), 2.0 * (y * z + x * w), 1.0 - 2.0 * (x * x + y * y)],
    ];
    let mut out = IDENTITY;
    for row in 0..3 {
        for col in 0..3 {
            out[row][col] = r[row][col] * s[col];
        }
        out[row][3] = t[row];
    }
    out
}

fn mul(a: &M4, b: &M4) -> M4 {
    let mut out = [[0.0; 4]; 4];
    for (r, row) in out.iter_mut().enumerate() {
        for (c, v) in row.iter_mut().enumerate() {
            *v = (0..4).map(|k| a[r][k] * b[k][c]).sum();
        }
    }
    out
}

fn transform_point(m: &M4, p: [f32; 3]) -> [f32; 3] {
    let p = p.map(f64::from);
    std::array::from_fn(|r| (m[r][0] * p[0] + m[r][1] * p[1] + m[r][2] * p[2] + m[r][3]) as f32)
}

/// The matrix that moves normals (the inverse transpose of `m`'s upper
/// 3 by 3) and `m`'s determinant. A singular matrix gives the identity.
fn normal_matrix(m: &M4) -> ([[f64; 3]; 3], f64) {
    let (a, b, c) = (m[0][0], m[0][1], m[0][2]);
    let (d, e, f) = (m[1][0], m[1][1], m[1][2]);
    let (g, h, i) = (m[2][0], m[2][1], m[2][2]);
    let cofactors = [
        [e * i - f * h, -(d * i - f * g), d * h - e * g],
        [-(b * i - c * h), a * i - c * g, -(a * h - b * g)],
        [b * f - c * e, -(a * f - c * d), a * e - b * d],
    ];
    let det = a * cofactors[0][0] + b * cofactors[0][1] + c * cofactors[0][2];
    if det.abs() < 1e-12 {
        return ([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], det);
    }
    (cofactors.map(|row| row.map(|v| v / det)), det)
}

fn transform_normal(m: &[[f64; 3]; 3], n: [f32; 3]) -> [f32; 3] {
    let n = n.map(f64::from);
    let v: [f64; 3] = std::array::from_fn(|r| m[r][0] * n[0] + m[r][1] * n[1] + m[r][2] * n[2]);
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len > 0.0 { v.map(|x| (x / len) as f32) } else { [0.0, 0.0, 1.0] }
}

/// A normal per vertex from the triangles that share it, for a primitive
/// that has none of its own.
fn geometric_normals(positions: &[[f32; 3]], indices: &[u32]) -> Vec<[f32; 3]> {
    let mut sums = vec![[0.0f64; 3]; positions.len()];
    for t in indices.chunks_exact(3) {
        let (Some(a), Some(b), Some(c)) = (
            positions.get(t[0] as usize),
            positions.get(t[1] as usize),
            positions.get(t[2] as usize),
        ) else {
            continue;
        };
        let u: [f64; 3] = std::array::from_fn(|k| f64::from(b[k] - a[k]));
        let v: [f64; 3] = std::array::from_fn(|k| f64::from(c[k] - a[k]));
        let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        for &i in t {
            for (s, x) in sums[i as usize].iter_mut().zip(n) {
                *s += x;
            }
        }
    }
    sums.into_iter()
        .map(|s| {
            let len = (s[0] * s[0] + s[1] * s[1] + s[2] * s[2]).sqrt();
            if len > 0.0 { s.map(|x| (x / len) as f32) } else { [0.0, 0.0, 1.0] }
        })
        .collect()
}

#[cfg(test)]
#[path = "gltf_tests.rs"]
mod tests;
