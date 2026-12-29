//! Halo 3's plants (docs/games/h3/plants.md): the grass, ferns, vines,
//! small rocks and rubble its levels scatter, which it calls decorators.
//!
//! | Halo 3 | Here |
//! |---|---|
//! | `sbsp.decorator_sets`, the `dctr` tags a structure uses | [`sets`], [`Set`] |
//! | `sbsp.clusters[].decorator_groups`, a run of instances of one set | [`groups`], [`Group`] |
//! | the decorator resource's vertex buffers, 16 bytes a plant | [`Packed`] |
//! | the set's `mode`, one strip of vertices a kind | [`source`], [`Shape`] |
//!
//! An instance is two big-endian words and two bytes-of-four: its place in
//! the group's box, the kind of its set it shows (high byte) and how far it
//! moves (low byte), a quaternion whose squared length is its size, and the
//! light it stands in, baked.
//!
//! [`field`] says what becomes of a structure's plants, [`tags`] writes a
//! set as Halo 2's.

use std::io::{Read, Seek};

use h3_map::resource::MapSet;
use h3_map::tag::Struct;
use h3_map::{FourCc, H3Map, TagId as H3Id};

use crate::geometry::{self, Buffers, Compression, MeshDef, VertexBuffer};
use crate::structure::{block, floats, int, resource_of};
use crate::{Error, Result, invalid};

pub mod field;
pub mod tags;

/// The set's group.
pub const GROUP: &str = "dctr";
/// Bytes a plant.
pub const INSTANCE: usize = 16;
/// A texel's least alpha that draws (`decorators.h`,
/// `k_decorator_alpha_test_threshold`).
pub const ALPHA: f32 = 0.3;

/// How a set is lit and moves (`render_shader`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Look {
    /// Bends in the wind.
    #[default]
    Wind,
    Still,
    /// Only its baked light.
    Unlit,
    /// Its baked light and the sun.
    Sun,
    /// Waves as under water.
    Wavy,
    /// Light on its sunward side, dark behind.
    Shaded,
}

impl Look {
    fn of(value: i64) -> Result<Self> {
        Ok(match value {
            0 => Self::Wind,
            1 => Self::Still,
            2 => Self::Unlit,
            3 => Self::Sun,
            4 => Self::Wavy,
            5 => Self::Shaded,
            other => return Err(invalid(format!("a decorator set's render shader is {other}"))),
        })
    }
}

/// One kind of a set: what the level's author laid with it. The placed
/// plants hold what came of the ranges, so only the mesh is read here.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Kind {
    pub mesh: i32,
    pub scale: [f32; 2],
    pub wind: [f32; 2],
}

/// A decorator set.
#[derive(Debug, Clone, PartialEq)]
pub struct Set {
    pub path: String,
    pub model: H3Id,
    /// `None` for a set that names no texture.
    pub texture: Option<H3Id>,
    pub look: Look,
    pub is_two_sided: bool,
    /// Where it starts to fade and where it is gone, in world units.
    pub fade: [f32; 2],
    /// Its dark side's light and how much brighter the other is.
    pub shade: [f32; 2],
    /// How the sun falls on a surface by its cosine `c`:
    /// `(c * [0] + [1]) * c + [2]`.
    pub lobe: [f32; 3],
    /// It hangs, and takes its light from the air and not from the ground.
    pub hangs: bool,
    pub kinds: Vec<Kind>,
}

/// Reads the set `id`.
pub fn set<R: Read + Seek>(map: &mut H3Map<R>, id: H3Id) -> Result<Set> {
    let path = map.tag_name(id).ok_or_else(|| invalid("a decorator set has no name"))?.to_owned();
    let tag = map.read_typed(id)?;
    let r = &tag.root;
    let model = r.tag_ref("model").ok_or_else(|| invalid(format!("{path}: no model")))?.datum;
    if model.is_none() {
        return Err(invalid(format!("{path}: names no model")));
    }
    let float = |name: &str| r.float(name).ok_or_else(|| invalid(format!("{path}: no {name}")));
    let kinds = block(r, "types")?
        .iter()
        .map(|t| Ok(Kind { mesh: int(t, "mesh_index")? as i32, scale: floats(t, "scale")?, wind: floats(t, "wind")? }))
        .collect::<Result<_>>()?;
    Ok(Set {
        model,
        texture: r.tag_ref("texture").map(|t| t.datum).filter(|t| !t.is_none()),
        look: Look::of(int(r, "render_shader")?)?,
        is_two_sided: r.flag_names("render_flags").is_some_and(|f| f.contains(&"two_sided")),
        fade: [float("start_fade")?, float("end_fade")?],
        shade: [float("shaded_dark")?, float("shaded_bright")?],
        lobe: floats(r, "translucency_abc")?,
        hangs: r.enum_name("light_sampling") == Some("hanging"),
        kinds,
        path,
    })
}

/// The sets a structure uses, as its groups number them.
pub fn sets(sbsp: &Struct) -> Result<Vec<Option<H3Id>>> {
    let ids = block(sbsp, "decorator_sets")?.iter().map(|s| {
        s.tag_ref("decorator_set_reference").map(|t| t.datum).filter(|id| !id.is_none())
    });
    Ok(ids.collect())
}

/// A run of one set's plants in one cluster.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Group {
    pub cluster: usize,
    pub set: usize,
    /// Which of the decorator resource's buffers, and the first byte in it.
    pub buffer: usize,
    pub offset: usize,
    pub count: usize,
    /// The least corner of the group's box, and how far one step of a
    /// plant's place goes.
    pub least: [f32; 3],
    pub step: [f32; 3],
    pub centre: [f32; 3],
    pub radius: f32,
}

/// Every group of a structure that has plants.
pub fn groups(sbsp: &Struct) -> Result<Vec<Group>> {
    let mut out = Vec::new();
    for (cluster, c) in block(sbsp, "clusters")?.iter().enumerate() {
        for g in block(c, "decorator_groups")? {
            let count = int(g, "decorator_placement_count")? as u16;
            if count == 0 {
                continue;
            }
            let index = |name: &str| -> Result<usize> {
                usize::try_from(int(g, name)?).map_err(|_| invalid(format!("cluster {cluster}: a decorator group has no {name}")))
            };
            out.push(Group {
                cluster,
                set: index("decorator_set_index")?,
                buffer: index("decorator_instance_buffer_index")?,
                offset: index("decorator_instance_buffer_offset")?,
                count: usize::from(count),
                least: floats(g, "position_bounds_minimum")?,
                step: floats(g, "position_bounds_size")?,
                centre: floats(g, "bounding_sphere_center")?,
                radius: g.float("bounding_sphere_radius").unwrap_or(0.0),
            });
        }
    }
    Ok(out)
}

/// The decorator resource of structure `id`: the buffers its groups name.
pub fn buffers<R: Read + Seek>(maps: &mut MapSet<R>, id: H3Id, sbsp: &Struct) -> Result<Buffers> {
    let zone = maps.main.zone()?;
    let play = maps.main.play()?;
    let datum = int(sbsp, "decorator_zone_asset_datum_1")? as u32;
    let index = resource_of(&zone, id, datum, "decorators")?;
    let data = maps.read_resource(&zone, &play, index)?;
    geometry::read_buffers(&data)
}

/// The bytes of `group` in `buffers`.
pub fn instances<'a>(buffers: &'a Buffers, group: &Group) -> Result<&'a [u8]> {
    let what = || format!("cluster {}: {} plants of set {}", group.cluster, group.count, group.set);
    let Some(buffer) = buffers.vertex.get(group.buffer) else {
        return Err(invalid(format!("{} name buffer {} of {}", what(), group.buffer, buffers.vertex.len())));
    };
    if usize::from(buffer.stride) != INSTANCE {
        return Err(invalid(format!("{} are {} bytes each, not {INSTANCE}", what(), buffer.stride)));
    }
    let end = group.offset + group.count * INSTANCE;
    buffer.data.get(group.offset..end).ok_or_else(|| invalid(format!("{} run past their buffer's {} bytes", what(), buffer.data.len())))
}

/// A plant as its buffer has it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Packed {
    pub place: [u16; 3],
    pub kind: u8,
    pub motion: u8,
    /// `i, j, k, w`, over 127.
    pub turn: [i8; 4],
    /// Red, green, blue and an exponent, over 255.
    pub light: [u8; 4],
}

impl Packed {
    /// Halo 3's `USHORT4`, `BYTE4N` and `D3DCOLOR`, as the disc orders them:
    /// a vertex fetch takes a four-byte word's lowest byte first.
    pub fn of(b: &[u8; INSTANCE]) -> Self {
        let half = |at: usize| u16::from_be_bytes([b[at], b[at + 1]]);
        Self {
            place: [half(0), half(2), half(4)],
            kind: b[6],
            motion: b[7],
            turn: [b[11] as i8, b[10] as i8, b[9] as i8, b[8] as i8],
            light: [b[13], b[14], b[15], b[12]],
        }
    }

    /// The quaternion as the vertex shader reads it.
    pub fn quaternion(&self) -> [f32; 4] {
        self.turn.map(|v| (f32::from(v) / 127.0).max(-1.0))
    }

    /// The size: a point turned by a quaternion that is not a unit is
    /// scaled by its squared length.
    pub fn scale(&self) -> f32 {
        self.quaternion().iter().map(|v| v * v).sum()
    }

    /// The light, before the view's exposure.
    pub fn light(&self) -> [f32; 3] {
        let [r, g, b, e] = self.light.map(|v| f32::from(v) / 255.0);
        [r, g, b].map(|v| v * (e * 63.75 - 31.75).exp2())
    }
}

/// Every plant of `bytes`.
pub fn packed(bytes: &[u8]) -> impl Iterator<Item = Packed> + '_ {
    bytes.chunks_exact(INSTANCE).map(|b| Packed::of(b.try_into().expect("an instance's bytes")))
}

/// A decorator model's meshes and buffers, before they are decoded.
pub struct Source {
    pub path: String,
    pub meshes: Vec<MeshDef>,
    /// Each kind's run of the first mesh's vertices: the first, and how many.
    pub runs: Vec<[usize; 2]>,
    pub compression: Vec<Compression>,
    pub buffers: Buffers,
    /// Where its bytes came from when not from this map.
    pub losses: Vec<String>,
}

/// Reads the model `id` of a set.
pub fn source<R: Read + Seek>(maps: &mut MapSet<R>, id: H3Id) -> Result<Source> {
    let path = maps.main.tag_name(id).ok_or_else(|| invalid("a decorator model has no name"))?.to_owned();
    let tag = maps.main.read_typed(id)?;
    let mut losses = Vec::new();
    let buffers = crate::model::buffers_of(maps, id, &tag, &path, &mut losses)?;
    let meshes = block(&tag.root, "meshes")?;
    let runs = match meshes.first() {
        Some(mesh) => block(mesh, "subparts")?
            .iter()
            .map(|s| Ok([int(s, "index_start")? as u16, int(s, "index_count")? as u16].map(usize::from)))
            .collect::<Result<_>>()?,
        None => Vec::new(),
    };
    Ok(Source {
        meshes: meshes.iter().map(MeshDef::from_tag).collect::<Result<_>>()?,
        runs,
        compression: block(&tag.root, "compression_info")?.iter().map(Compression::from_tag).collect::<Result<_>>()?,
        buffers,
        losses,
        path,
    })
}

/// One kind of a set as triangles.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Shape {
    pub vertices: Vec<geometry::Vertex>,
    pub triangles: Vec<[u16; 3]>,
}

impl Source {
    /// The set's kinds. An instance's [`Packed::kind`] is a place in them.
    pub fn shapes(&self) -> Result<Vec<Shape>> {
        let [mesh] = self.meshes.as_slice() else {
            return Err(Error::Unsupported(format!("{}: {} meshes in a plant's model", self.path, self.meshes.len())));
        };
        if mesh.index_buffer >= 0 || mesh.primitive != geometry::TRIANGLE_STRIP {
            return Err(Error::Unsupported(format!(
                "{}: a plant's model of primitive {} with index buffer {}",
                self.path, mesh.primitive, mesh.index_buffer
            )));
        }
        let buffer = usize::try_from(mesh.vertex_buffers[0]).ok().and_then(|b| self.buffers.vertex.get(b));
        let (Some(buffer), Some(bounds)) = (buffer, self.compression.first()) else {
            return Err(invalid(format!("{}: a plant's model has no vertices or no bounds", self.path)));
        };
        let vertices = vertices(buffer, bounds)?;
        self.runs.iter().map(|run| shape(buffer, &vertices, *run)).collect::<Result<_>>().map_err(|e| invalid(format!("{}: {e}", self.path)))
    }
}

/// The strip of `count` vertices from `first`, each vertex once.
fn shape(buffer: &VertexBuffer, vertices: &[geometry::Vertex], [first, count]: [usize; 2]) -> Result<Shape> {
    let stride = usize::from(buffer.stride);
    let (Some(run), Some(bytes)) = (vertices.get(first..first + count), buffer.data.get(first * stride..(first + count) * stride)) else {
        return Err(invalid(format!("vertices {first}+{count} of {}", vertices.len())));
    };
    let mut out = Shape::default();
    let mut seen = std::collections::HashMap::new();
    let strip: Vec<u16> = bytes
        .chunks_exact(stride)
        .zip(run)
        .map(|(bytes, vertex)| {
            *seen.entry(bytes).or_insert_with(|| {
                out.vertices.push(*vertex);
                out.vertices.len() as u16 - 1
            })
        })
        .collect();
    let triangles = geometry::triangles(&strip, geometry::TRIANGLE_STRIP, 0, strip.len())?;
    out.triangles = triangles.into_iter().map(|t| t.map(|i| i as u16)).collect();
    Ok(out)
}

/// The vertices of a decorator buffer, expanded over `bounds`.
pub fn vertices(buffer: &VertexBuffer, bounds: &Compression) -> Result<Vec<geometry::Vertex>> {
    if buffer.declaration != geometry::DECL_DECORATOR || buffer.stride != 16 {
        return Err(invalid(format!(
            "declaration {} stride {} is not a decorator's vertices",
            buffer.declaration, buffer.stride
        )));
    }
    let of = |b: &[u8]| {
        let unit = |at: usize| geometry::unorm16(u16::from_be_bytes([b[at], b[at + 1]]));
        geometry::Vertex {
            position: std::array::from_fn(|k| geometry::expand(unit(2 * k), bounds.position[k])),
            texcoord: std::array::from_fn(|k| geometry::expand(unit(8 + 2 * k), bounds.texcoord[k])),
            normal: geometry::dhen3n(u32::from_be_bytes([b[12], b[13], b[14], b[15]])),
            ..geometry::Vertex::default()
        }
    };
    Ok(buffer.data.chunks_exact(16).map(of).collect())
}

/// Every set tag of the map, in the order the level's own list of them has
/// (`scnr +0x378`): a plant names its set by its place here.
pub fn all<R: Read + Seek>(maps: &H3Map<R>) -> Vec<H3Id> {
    maps.tags_of_group(FourCc::new(GROUP).expect("fourcc"))
}

#[cfg(test)]
#[path = "plants_tests.rs"]
mod tests;
