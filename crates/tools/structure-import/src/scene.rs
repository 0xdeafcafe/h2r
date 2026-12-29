//! A mesh file's contents, whatever its format
//! (docs/apps/studio/structure-import.md, "What goes in").
//!
//! A scene is in the file's own axes and units: [`Scene::up`] and
//! [`Scene::metres`] say which, and the build turns them into the game's.
//! Every node transform of the file is already applied, so a mesh's
//! positions and normals are in the scene's space. Triangles wind
//! counter-clockwise seen from their front, in a right-handed space.

/// Which axis points up. Y up is glTF's (`+Z` towards the viewer); Z up is
/// the game's and Blender's (`+X` forward, `+Y` left).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Up {
    Y,
    Z,
}

/// A material's picture: RGBA, 8 bits a channel, rows from the top.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    /// The image's name in the file, or its file's stem; may be empty.
    pub name: String,
    pub width: u32,
    pub height: u32,
    /// `width * height * 4` bytes.
    pub rgba: Vec<u8>,
}

/// A material of the file.
#[derive(Clone, Debug, PartialEq)]
pub struct Material {
    /// The name as the file has it, symbols included ([`crate::names`]).
    pub name: String,
    /// The base colour the picture is multiplied by; white with a picture
    /// that needs none.
    pub colour: [f32; 4],
    /// The base colour picture.
    pub picture: Option<Picture>,
    /// Drawn from both sides.
    pub two_sided: bool,
    /// Drawn only where the picture covers: its clear texels are holes, as
    /// between the leaves of a tree. Elsewhere a picture's alpha says nothing
    /// of holes, since the game keeps masks in it.
    pub cut_out: bool,
}

/// One triangle: three vertices of its mesh and its material.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Triangle {
    pub vertices: [u32; 3],
    /// Index into [`Scene::materials`]; `None` when the file gives none.
    pub material: Option<u32>,
}

/// One object of the file.
#[derive(Clone, Debug, PartialEq)]
pub struct Mesh {
    /// The object's name in the file; may be empty.
    pub name: String,
    /// The placed object its solid faces belong to, which keep collision of
    /// their own; `None`: they are the structure's. Meshes of one number are
    /// one object.
    pub object: Option<u32>,
    pub positions: Vec<[f32; 3]>,
    /// A unit normal per position, or empty when the file gives none.
    pub normals: Vec<[f32; 3]>,
    /// A texture coordinate per position, `v` running down the picture
    /// (glTF's and the game's sense), or empty when the file gives none.
    pub uvs: Vec<[f32; 2]>,
    pub triangles: Vec<Triangle>,
}

/// A mesh file as read.
#[derive(Clone, Debug, PartialEq)]
pub struct Scene {
    pub up: Up,
    /// Metres to the file's unit; `None` when the format has no unit (OBJ).
    pub metres: Option<f32>,
    pub materials: Vec<Material>,
    pub meshes: Vec<Mesh>,
    /// What the reader left out, a line each.
    pub notes: Vec<String>,
}

impl Scene {
    /// Triangles over every mesh.
    pub fn triangles(&self) -> usize {
        self.meshes.iter().map(|m| m.triangles.len()).sum()
    }

    /// Whether the indices agree: every triangle's vertices and material in
    /// range, normals and coordinates empty or one a position, a picture's
    /// bytes its size. The readers return only scenes that pass.
    pub fn check(&self) -> Result<(), String> {
        for (i, m) in self.materials.iter().enumerate() {
            if let Some(p) = &m.picture
                && (p.width == 0
                    || p.height == 0
                    || p.rgba.len() != p.width as usize * p.height as usize * 4)
            {
                return Err(format!(
                    "material {i} ({}): a {} by {} picture of {} bytes",
                    m.name,
                    p.width,
                    p.height,
                    p.rgba.len()
                ));
            }
        }
        for (i, m) in self.meshes.iter().enumerate() {
            let n = m.positions.len();
            if !m.normals.is_empty() && m.normals.len() != n {
                return Err(format!("mesh {i} ({}): {} normals for {n} positions", m.name, m.normals.len()));
            }
            if !m.uvs.is_empty() && m.uvs.len() != n {
                return Err(format!(
                    "mesh {i} ({}): {} texture coordinates for {n} positions",
                    m.name,
                    m.uvs.len()
                ));
            }
            for (k, t) in m.triangles.iter().enumerate() {
                if t.vertices.iter().any(|&v| v as usize >= n) {
                    return Err(format!("mesh {i} ({}): triangle {k} names a vertex past {n}", m.name));
                }
                if t.material.is_some_and(|x| x as usize >= self.materials.len()) {
                    return Err(format!(
                        "mesh {i} ({}): triangle {k} names a material past {}",
                        m.name,
                        self.materials.len()
                    ));
                }
            }
        }
        Ok(())
    }
}
