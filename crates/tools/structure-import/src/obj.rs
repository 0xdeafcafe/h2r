//! A Wavefront `.obj` read as a [`Scene`]
//! (docs/apps/studio/structure-import.md, "What goes in").
//!
//! `o` and `g` lines start a mesh. An OBJ gives each attribute its own
//! index, so a mesh's vertices are the distinct (position, texture
//! coordinate, normal) triples its faces use. A face of more than three
//! corners is triangulated (a fan from the first corner when that is
//! valid, ear clipping when the face is concave). Lines, points and
//! free-form curves and surfaces are counted and left out; a face of fewer
//! than three corners is counted and left out. The `.mtl` the file names is read from its
//! folder, with the picture of each `map_Kd`; one that is missing is a
//! note.

use std::collections::HashMap;
use std::path::{Component, Path};

use crate::scene::{Material, Mesh, Picture, Scene, Triangle, Up};
use crate::{Error, Result, picture};

fn read_err(message: impl Into<String>) -> Error {
    Error::Read(message.into())
}

/// Reads the `.obj` file `bytes`; `dir` is the folder its `.mtl` and their
/// pictures are read from.
pub fn read(bytes: &[u8], dir: Option<&Path>) -> Result<Scene> {
    let text = String::from_utf8_lossy(bytes);
    let mut state = State {
        dir,
        positions: Vec::new(),
        uvs: Vec::new(),
        normals: Vec::new(),
        materials: Vec::new(),
        material_ids: HashMap::new(),
        pictures: HashMap::new(),
        current: Builder::new(String::new()),
        material: None,
        meshes: Vec::new(),
        notes: Vec::new(),
        curves: 0,
        short_faces: 0,
    };
    for (n, line) in text.lines().enumerate() {
        state.line(line.trim(), n + 1)?;
    }
    state.current.finish(&mut state.meshes, &mut state.notes);
    if state.curves > 0 {
        state.notes.push(format!("{} line, point or curve statements left out", state.curves));
    }
    if state.short_faces > 0 {
        state.notes.push(format!("{} faces with fewer than 3 corners left out", state.short_faces));
    }
    let left_out = state.curves + state.short_faces;
    if left_out > 0 && state.meshes.iter().all(|m| m.triangles.is_empty()) {
        return Err(Error::NoTriangles {
            file: "the file".to_owned(),
            left_out,
            unit: "statements",
        });
    }
    let scene = Scene {
        up: Up::Y,
        metres: None,
        materials: state.materials,
        meshes: state.meshes,
        notes: state.notes,
    };
    scene.check().map_err(Error::Read)?;
    Ok(scene)
}

/// A mesh being built: its vertices keyed by the triple that makes each.
struct Builder {
    name: String,
    keys: HashMap<(usize, Option<usize>, Option<usize>), u32>,
    positions: Vec<[f32; 3]>,
    uvs: Vec<Option<[f32; 2]>>,
    normals: Vec<Option<[f32; 3]>>,
    triangles: Vec<Triangle>,
}

impl Builder {
    fn new(name: String) -> Self {
        Self {
            name,
            keys: HashMap::new(),
            positions: Vec::new(),
            uvs: Vec::new(),
            normals: Vec::new(),
            triangles: Vec::new(),
        }
    }

    /// Moves the mesh to `meshes` when it has triangles. Texture
    /// coordinates some vertices lack are zero; normals some lack drop all.
    fn finish(&mut self, meshes: &mut Vec<Mesh>, notes: &mut Vec<String>) {
        let b = std::mem::replace(self, Self::new(String::new()));
        if b.triangles.is_empty() {
            return;
        }
        let mut mesh = Mesh {
            name: b.name,
            object: None,
            positions: b.positions,
            normals: Vec::new(),
            uvs: Vec::new(),
            triangles: b.triangles,
        };
        if b.uvs.iter().any(Option::is_some) {
            if b.uvs.iter().any(Option::is_none) {
                notes.push(format!("mesh {}: some vertices have no texture coordinates; zero is used", mesh.name));
            }
            mesh.uvs = b.uvs.iter().map(|u| u.unwrap_or([0.0, 0.0])).collect();
        }
        if b.normals.iter().any(Option::is_some) {
            if b.normals.iter().all(Option::is_some) {
                mesh.normals = b.normals.iter().map(|n| n.unwrap_or([0.0, 0.0, 1.0])).collect();
            } else {
                notes.push(format!("mesh {}: some vertices have no normal; none are kept", mesh.name));
            }
        }
        meshes.push(mesh);
    }
}

struct State<'a> {
    dir: Option<&'a Path>,
    positions: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    normals: Vec<[f32; 3]>,
    materials: Vec<Material>,
    material_ids: HashMap<String, u32>,
    pictures: HashMap<String, Option<Picture>>,
    current: Builder,
    material: Option<u32>,
    meshes: Vec<Mesh>,
    notes: Vec<String>,
    /// Line, point and free-form statements seen.
    curves: usize,
    /// Faces of fewer than three corners seen.
    short_faces: usize,
}

/// A face's corners as triangles of corner indices. A fan from the first
/// corner when every triangle of it turns the face's way (a convex face, or
/// one the first corner sees whole); otherwise ear clipping
/// (`mesh_edit::triangulate`), which takes a concave face.
fn triangulate(points: &[[f32; 3]]) -> Vec<[usize; 3]> {
    let fan: Vec<[usize; 3]> = (1..points.len() - 1).map(|k| [0, k, k + 1]).collect();
    if points.len() <= 3 {
        return fan;
    }
    let p = |i: usize| points[i].map(f64::from);
    let mut normal = [0.0f64; 3];
    for i in 0..points.len() {
        let (a, b) = (p(i), p((i + 1) % points.len()));
        normal[0] += (a[1] - b[1]) * (a[2] + b[2]);
        normal[1] += (a[2] - b[2]) * (a[0] + b[0]);
        normal[2] += (a[0] - b[0]) * (a[1] + b[1]);
    }
    let turns_wrong = fan.iter().any(|&[a, b, c]| {
        let (a, b, c) = (p(a), p(b), p(c));
        let u: [f64; 3] = std::array::from_fn(|k| b[k] - a[k]);
        let v: [f64; 3] = std::array::from_fn(|k| c[k] - a[k]);
        let cross = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        cross.iter().zip(normal).map(|(x, n)| x * n).sum::<f64>() < 0.0
    });
    if turns_wrong { mesh_edit::triangulate(points) } else { fan }
}

fn floats<const N: usize>(rest: &str, defaults: [f32; N], n: usize) -> Result<[f32; N]> {
    let mut out = defaults;
    let mut words = rest.split_whitespace();
    for slot in out.iter_mut() {
        let Some(w) = words.next() else { break };
        *slot = w
            .parse::<f32>()
            .ok()
            .filter(|v| v.is_finite())
            .ok_or_else(|| read_err(format!("line {n}: {w:?} is not a number")))?;
    }
    Ok(out)
}

impl State<'_> {
    fn line(&mut self, line: &str, n: usize) -> Result<()> {
        let (key, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let rest = rest.trim();
        match key {
            "v" => {
                let need = rest.split_whitespace().count();
                if need < 3 {
                    return Err(read_err(format!("line {n}: a position needs three numbers")));
                }
                self.positions.push(floats(rest, [0.0; 3], n)?);
            }
            "vt" => {
                let [u, v] = floats(rest, [0.0; 2], n)?;
                self.uvs.push([u, 1.0 - v]);
            }
            "vn" => {
                let v = floats(rest, [0.0, 0.0, 1.0], n)?;
                self.normals.push(v);
            }
            "f" => self.face(rest, n)?,
            "o" | "g" => {
                if self.current.triangles.is_empty() {
                    self.current.name = rest.to_owned();
                } else {
                    self.current.finish(&mut self.meshes, &mut self.notes);
                    self.current = Builder::new(rest.to_owned());
                }
            }
            "usemtl" => self.material = Some(self.material_id(rest)),
            "mtllib" => self.mtllib(rest),
            "l" | "p" | "cstype" | "curv" | "curv2" | "surf" | "parm" | "trim" | "hole" | "scrv" | "sp" | "end" | "deg"
            | "bmat" | "step" => self.curves += 1,
            _ => {}
        }
        Ok(())
    }

    fn material_id(&mut self, name: &str) -> u32 {
        if let Some(&id) = self.material_ids.get(name) {
            return id;
        }
        let id = self.materials.len() as u32;
        self.materials.push(Material {
            name: name.to_owned(),
            colour: [1.0; 4],
            picture: None,
            two_sided: false,
            cut_out: false,
        });
        self.material_ids.insert(name.to_owned(), id);
        id
    }

    /// An index of a face corner as one into an array of `len` entries.
    fn resolve(word: &str, len: usize, what: &str, n: usize) -> Result<usize> {
        let i: isize = word
            .parse()
            .map_err(|_| read_err(format!("line {n}: {word:?} is not a {what} index")))?;
        let at = if i > 0 { i - 1 } else { len as isize + i };
        if i == 0 || at < 0 || at as usize >= len {
            return Err(read_err(format!("line {n}: {what} index {i} of {len}")));
        }
        Ok(at as usize)
    }

    fn face(&mut self, rest: &str, n: usize) -> Result<()> {
        let mut corners = Vec::new();
        for word in rest.split_whitespace() {
            let mut parts = word.split('/');
            let v = Self::resolve(parts.next().unwrap_or(""), self.positions.len(), "position", n)?;
            let vt = match parts.next() {
                Some(w) if !w.is_empty() => Some(Self::resolve(w, self.uvs.len(), "texture coordinate", n)?),
                _ => None,
            };
            let vn = match parts.next() {
                Some(w) if !w.is_empty() => Some(Self::resolve(w, self.normals.len(), "normal", n)?),
                _ => None,
            };
            corners.push(self.vertex(v, vt, vn));
        }
        if corners.len() < 3 {
            self.short_faces += 1;
            return Ok(());
        }
        let points: Vec<[f32; 3]> = corners.iter().map(|&c| self.current.positions[c as usize]).collect();
        for [a, b, c] in triangulate(&points) {
            self.current.triangles.push(Triangle {
                vertices: [corners[a], corners[b], corners[c]],
                material: self.material,
            });
        }
        Ok(())
    }

    fn vertex(&mut self, v: usize, vt: Option<usize>, vn: Option<usize>) -> u32 {
        if let Some(&id) = self.current.keys.get(&(v, vt, vn)) {
            return id;
        }
        let (position, uv, normal) = (self.positions[v], vt.map(|i| self.uvs[i]), vn.map(|i| self.normals[i]));
        let b = &mut self.current;
        b.positions.push(position);
        b.uvs.push(uv);
        b.normals.push(normal);
        let id = (b.positions.len() - 1) as u32;
        b.keys.insert((v, vt, vn), id);
        id
    }

    /// The bytes of the file `name` beside the `.obj`, or why not.
    fn file(&self, name: &str) -> std::result::Result<Vec<u8>, String> {
        let relative = Path::new(name);
        if relative
            .components()
            .any(|c| !matches!(c, Component::Normal(_) | Component::CurDir))
        {
            return Err(format!("{name:?} must be a plain relative file"));
        }
        let dir = self.dir.ok_or_else(|| format!("{name:?} has no folder to read from"))?;
        let path = dir.join(relative);
        hostfs::read(&path).map_err(|e| format!("{}: {e}", path.display()))
    }

    fn mtllib(&mut self, name: &str) {
        let text = match self.file(name) {
            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(e) => {
                self.notes.push(format!("material library {name}: {e}"));
                return;
            }
        };
        let mut current: Option<u32> = None;
        for line in text.lines() {
            let line = line.trim();
            let (key, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
            let rest = rest.trim();
            if key == "newmtl" {
                current = Some(self.material_id(rest));
                continue;
            }
            let Some(id) = current else { continue };
            match key {
                "Kd" => {
                    if let Ok(c) = floats(rest, [1.0; 3], 0) {
                        let m = &mut self.materials[id as usize];
                        m.colour[..3].copy_from_slice(&c);
                    }
                }
                "d" => {
                    if let Ok([d]) = floats(rest, [1.0], 0) {
                        self.materials[id as usize].colour[3] = d;
                    }
                }
                "map_Kd" => {
                    let file = if rest.starts_with('-') {
                        rest.split_whitespace().last().unwrap_or("")
                    } else {
                        rest
                    };
                    let picture = self.picture(file);
                    self.materials[id as usize].picture = picture;
                }
                _ => {}
            }
        }
    }

    /// The picture file `name`, decoded once; a note when it fails.
    fn picture(&mut self, name: &str) -> Option<Picture> {
        if let Some(p) = self.pictures.get(name) {
            return p.clone();
        }
        let stem = Path::new(name)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(name)
            .to_owned();
        let decoded = match self.file(name) {
            Ok(bytes) => match picture::decode(&bytes, &stem) {
                Ok(p) => Some(p),
                Err(e) => {
                    self.notes.push(format!("picture {name}: {e}"));
                    None
                }
            },
            Err(e) => {
                self.notes.push(format!("picture {name}: {e}"));
                None
            }
        };
        self.pictures.insert(name.to_owned(), decoded.clone());
        decoded
    }
}

#[cfg(test)]
#[path = "obj_tests.rs"]
mod tests;
