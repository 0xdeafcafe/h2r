//! Material pictures on the Make page. The preview and package import use
//! the same graph with different names for its pictures.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use map::{FourCC, TagId};
use native_render::gpu::Image;
use scenario_edit::native_view::preview::{self, Shape};
use shader_edit::graph::{
    Combine, Cover, Document, End, Graph, Kind, NodeId, ObjectBlock, Op, Sum, Value,
};
use shader_edit::instance::{ShaderTag, Slot, SlotKind, SlotValue};
use tags::repo::TagKey;

use crate::App;
use crate::app::graph_picture::{self, Mesh, Painter, Shown};
use crate::app::model_view::laid::{Tile, named_sheets};
use crate::app::pixels::tag_text;
use crate::app::tag_api;
use crate::asset_maker::references::{Output, Target};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Role {
    Colour,
    Bumps,
    Detail,
    Shine,
    Glow,
    Opacity,
}

impl Role {
    fn id(self) -> &'static str {
        match self {
            Self::Colour => "colour",
            Self::Bumps => "bumps",
            Self::Detail => "detail",
            Self::Shine => "shine",
            Self::Glow => "glow",
            Self::Opacity => "opacity",
        }
    }

    fn from_slot(name: &str) -> Option<Self> {
        // The reflection around an object is a cube map, not a shine mask.
        let name = name
            .trim_end_matches(|c: char| c.is_ascii_digit())
            .trim_end();
        Some(match name {
            "Base map" | "Foreground map" | "Background map" => Self::Colour,
            "Bump map" => Self::Bumps,
            "Detail map" | "First detail map" | "Second detail map" | "Third detail map"
            | "Fine detail map" => Self::Detail,
            "Specular map" | "Specular mask map" | "Reflection mask map" => Self::Shine,
            "Self-illumination map" | "Self-illumination detail map" | "Bloom map" => Self::Glow,
            "Alpha test map" | "Second alpha test map" => Self::Opacity,
            _ => return None,
        })
    }

    fn surface(self) -> &'static str {
        match self {
            Self::Detail => "colour",
            Self::Bumps => "normal",
            _ => self.id(),
        }
    }
}

#[derive(Clone)]
pub(crate) struct MaterialRow {
    pub role: String,
    pub target: Target,
    pub tile: bool,
    /// The compiled bitmap slot of a shader, or the picture node of a graph.
    pub slot: usize,
    kind: Role,
    uv: Option<Tile>,
}

fn slot_role(names: &mut BTreeMap<Role, usize>, kind: Role) -> String {
    let count = names.entry(kind).or_default();
    *count += 1;
    if *count > 1 {
        format!("{}-{count}", kind.id())
    } else {
        kind.id().to_owned()
    }
}

struct Row {
    role: Role,
    slot: usize,
    bitmap: String,
    image: usize,
    repeat: bool,
    uv: Option<Tile>,
}

fn shader_rows(shader: &ShaderTag, find: impl Fn(&str) -> Option<TagId>) -> Vec<Row> {
    let names = shader.names();
    let sheets = named_sheets(shader, &find);
    let mut rows: Vec<_> = (0..shader.slots(SlotKind::Bitmap))
        .filter_map(|index| {
            let slot = Slot::new(SlotKind::Bitmap, index);
            let name = &names.of(slot)?.name;
            let role = Role::from_slot(name)?;
            let Some(SlotValue::Bitmap {
                path: Some(path),
                image,
                ..
            }) = shader.value(slot)
            else {
                return None;
            };
            if path.starts_with("rasterizer\\") || path.split('\\').any(|p| p == "default_bitmaps")
            {
                return None;
            }
            let image = usize::try_from(image).unwrap_or(0);
            let uv = sheets
                .iter()
                .find(|sheet| {
                    sheet.name == *name && sheet.image == image && Some(sheet.bitmap) == find(&path)
                })
                .and_then(|sheet| sheet.tile);
            let repeat = uv.is_some_and(|tile| tile != Tile::default()) || role == Role::Detail;
            Some(Row {
                role,
                slot: index,
                bitmap: path,
                image,
                repeat,
                uv,
            })
        })
        .collect();
    rows.sort_by_key(|row| row.role);
    rows
}

/// The first use in this order decides what a texture shared by several
/// inputs is made as. The draft keeps all of its connections.
fn graph_rows(graph: &Graph) -> Vec<Row> {
    let Some(surface) = graph.surface() else {
        return Vec::new();
    };
    let mut uses = BTreeMap::new();
    for (port, role) in [
        ("colour", Role::Colour),
        ("normal", Role::Bumps),
        ("shine", Role::Shine),
        ("gloss", Role::Shine),
        ("reflection", Role::Shine),
        ("glow", Role::Glow),
        ("opacity", Role::Opacity),
    ] {
        let mut pending = graph
            .source(surface.id, port)
            .into_iter()
            .map(|end| end.node)
            .collect::<Vec<_>>();
        let mut seen = BTreeSet::new();
        while let Some(id) = pending.pop() {
            if !seen.insert(id) {
                continue;
            }
            let Some(node) = graph.node(id) else { continue };
            if !node.off {
                let (kind, repeat) = match &node.kind {
                    Kind::Normal { repeat, .. } => (Role::Bumps, *repeat),
                    Kind::Detail { .. } => (Role::Detail, true),
                    Kind::Texture { repeat, .. } => (role, *repeat),
                    _ => (role, false),
                };
                if let Some(bitmap) = node.kind.picture().filter(|name| !name.is_empty()) {
                    uses.entry(id).or_insert_with(|| Row {
                        role: kind,
                        slot: id.0 as usize,
                        bitmap: bitmap.to_owned(),
                        image: 0,
                        repeat,
                        uv: None,
                    });
                }
            }
            pending.extend(
                graph
                    .wires
                    .iter()
                    .filter(|wire| wire.to.node == id)
                    .map(|wire| wire.from.node),
            );
        }
    }
    let mut rows: Vec<_> = uses.into_values().collect();
    rows.sort_by_key(|row| row.role);
    rows
}

fn graph_id(material: &str) -> Result<Option<u64>, String> {
    material
        .strip_prefix("graph:")
        .map(|id| {
            id.parse()
                .map_err(|_| format!("No material called {material}"))
        })
        .transpose()
}

fn tag_path(name: &str) -> &str {
    name.strip_prefix("bitm:").unwrap_or(name)
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    fn maker_shader(&self, material: &str) -> Result<ShaderTag, String> {
        let path = material
            .strip_prefix("shad:")
            .unwrap_or(material)
            .replace('/', "\\");
        let key = TagKey::new(FourCC(*b"shad"), path);
        let id = tag_api::find_key(self.shown_tags(), &key)
            .ok_or_else(|| format!("No material called {material} in this map"))?;
        self.shader_doc(id).map(|open| open.shader)
    }

    pub(crate) fn make_material_rows(&self, material: &str) -> Result<Vec<MaterialRow>, String> {
        let graph = graph_id(material)?;
        let rows = match graph {
            Some(id) => graph_rows(self.shader_graphs.get(id)?.doc.graph()),
            None => {
                let shader = self.maker_shader(material)?;
                shader_rows(&shader, |name| {
                    tag_api::find_tag(self.shown_tags(), &tag_text(name))
                })
            }
        };
        if rows.is_empty() {
            return Err("This material has no pictures Make can use".into());
        }
        if rows.len() > shader_edit::graph::MAX_TEXTURES {
            return Err(format!(
                "A material holds {} pictures",
                shader_edit::graph::MAX_TEXTURES
            ));
        }
        let mut names = BTreeMap::new();
        Ok(rows
            .into_iter()
            .map(|row| {
                let bitmap = tag_text(&row.bitmap);
                let package =
                    if graph.is_some() && tag_api::find_tag(self.shown_tags(), &bitmap).is_none() {
                        self.own_picture_of(&bitmap).map(|own| own.package)
                    } else {
                        None
                    };
                MaterialRow {
                    role: slot_role(&mut names, row.role),
                    target: Target::Bitmap {
                        bitmap,
                        image: row.image,
                        package,
                    },
                    tile: row.repeat,
                    slot: row.slot,
                    kind: row.role,
                    uv: row.uv,
                }
            })
            .collect())
    }

    /// The pictures Make needs, in the order the material uses when it is kept.
    pub(crate) fn make_material_slots(
        &self,
        material: &str,
    ) -> Result<Vec<(String, Target, bool)>, String> {
        Ok(self
            .make_material_rows(material)?
            .into_iter()
            .map(|row| (row.role, row.target, row.tile))
            .collect())
    }

    /// A draft of the material with its new pictures in place.
    pub(crate) fn make_material_graph(
        &self,
        material: &str,
        paths: &[String],
        name: &str,
    ) -> Result<Graph, String> {
        let rows = self.make_material_rows(material)?;
        if rows.len() != paths.len() {
            return Err("The material's pictures changed. Make them again.".into());
        }
        if let Some(id) = graph_id(material)? {
            let mut graph = self.shader_graphs.get(id)?.doc.graph().clone();
            graph.name = name.to_owned();
            for (row, path) in rows.iter().zip(paths) {
                let node = graph
                    .nodes
                    .iter_mut()
                    .find(|node| node.id.0 as usize == row.slot)
                    .ok_or("The material's pictures changed. Make them again.")?;
                match &mut node.kind {
                    Kind::Texture { picture, .. }
                    | Kind::Normal { picture, .. }
                    | Kind::Detail { picture } => {
                        *picture = tag_path(path).to_owned();
                    }
                    _ => return Err("The material's pictures changed. Make them again.".into()),
                }
            }
            return Ok(graph);
        }
        let template = self
            .maker_shader(material)?
            .template_path()
            .unwrap_or_default();
        let cutout = rows.iter().any(|row| row.kind == Role::Opacity)
            || template.contains("alphatest")
            || template.contains("alpha_test");
        let cover = if cutout {
            Cover::CutOut
        } else if template.contains("transparent") {
            Cover::Blend
        } else {
            Cover::Solid
        };
        surface_graph(&rows, paths, name, cover)
    }

    /// Draws a draft on the Material page's own ball, without editing the
    /// shader, bitmap tags, graph documents or packages.
    pub(crate) fn make_material_preview(
        &self,
        material: &str,
        outputs: &[Output],
    ) -> Result<PathBuf, String> {
        let first = outputs.first().ok_or("No pictures are ready")?;
        let rows = self.make_material_rows(material)?;
        if rows.len() != outputs.len()
            || rows.iter().zip(outputs).any(|(row, output)| {
                output.role != row.role || output.slot.as_ref() != Some(&row.target)
            })
        {
            return Err("The material's pictures changed. Make them again.".into());
        }
        let out = first.path.with_file_name("material-preview.png");
        let paths: Vec<_> = (0..outputs.len())
            .map(|n| format!("make-preview:{n}"))
            .collect();
        let graph = self.make_material_graph(material, &paths, "Draft material")?;
        let program = graph.compile().map_err(|e| e.to_string())?;
        let gpu = gfx::GfxContext::headless()
            .map_err(|e| format!("No renderer for the material preview: {e}"))?;
        let mut painter = Painter::new(&gpu.device, &gpu.queue);
        for (path, output) in paths.iter().zip(outputs) {
            let bytes = std::fs::read(&output.path)
                .map_err(|e| format!("{}: {e}", output.path.display()))?;
            let (w, h, rgba) = bitmap_edit::decode_png(&bytes)
                .map_err(|e| format!("{}: {e}", output.path.display()))?;
            painter.take(path, Some(&Image::from_rgba(w, h, rgba, Vec::new())));
        }
        let mesh = Mesh::ball();
        let shape = painter.shape(&mesh);
        let size = [360, 360];
        let (yaw, pitch) = Shape::Sphere.view();
        let camera = preview::framing_fill(mesh.bounds, yaw, pitch, size, 0.86);
        let target = graph_picture::Target::new(&gpu.device, size);
        let values = graph.values();
        let shown = Shown {
            program: &program,
            values: &values,
            on: None,
        };
        painter.draw(
            &target,
            &shape,
            Some(shown),
            &camera,
            &ObjectBlock::default(),
            graph_picture::BACKGROUND,
        );
        let rgba = crate::headless::read_texture(&gpu.device, &gpu.queue, target.colour())
            .map_err(|e| e.to_string())?;
        crate::headless::write_png(&out, &rgba, size[0], size[1]).map_err(|e| e.to_string())?;
        Ok(out)
    }
}

/// Builds a Studio surface from the named picture roles of a disc shader.
fn surface_graph(
    rows: &[MaterialRow],
    paths: &[String],
    name: &str,
    cover: Cover,
) -> Result<Graph, String> {
    let mut graph = Graph::new(name);
    graph.look.cover = cover;
    let surface = graph.surface().ok_or("The material has no surface")?.id;
    let mut doc = Document::open(graph).map_err(|e| e.to_string())?;
    let mut sources: BTreeMap<&str, End> = BTreeMap::new();
    let use_base_alpha = cover != Cover::Solid && !rows.iter().any(|row| row.kind == Role::Opacity);
    for (row, path) in rows.iter().zip(paths) {
        let picture = tag_path(path).to_owned();
        let kind = match row.kind {
            Role::Bumps => Kind::Normal {
                picture,
                repeat: row.tile,
            },
            Role::Detail => Kind::Detail { picture },
            _ => Kind::Texture {
                picture,
                repeat: row.tile,
            },
        };
        let node = add(&mut doc, kind)?;
        apply(
            &mut doc,
            Op::Name {
                node,
                name: row.role.clone(),
            },
        )?;
        let uv = row.uv.unwrap_or_default();
        place(&mut doc, node, uv, row.kind == Role::Detail)?;
        let port = row.kind.surface();
        let output = match row.kind {
            Role::Bumps => "normal",
            Role::Opacity => "alpha",
            _ => "colour",
        };
        let mut end = End::new(node, output);
        if let Some(previous) = sources.remove(port) {
            end = match row.kind {
                Role::Detail => {
                    connect(&mut doc, previous, node, "colour")?;
                    end
                }
                Role::Bumps => {
                    let mix = add(&mut doc, Kind::MixNormals)?;
                    connect(&mut doc, previous, mix, "a")?;
                    connect(&mut doc, end, mix, "b")?;
                    End::new(mix, "normal")
                }
                Role::Opacity => {
                    let multiply = add(&mut doc, Kind::Sum { sum: Sum::Multiply })?;
                    connect(&mut doc, previous, multiply, "a")?;
                    connect(&mut doc, end, multiply, "b")?;
                    End::new(multiply, "value")
                }
                _ => {
                    let blend = add(&mut doc, Kind::Combine { how: Combine::Add })?;
                    connect(&mut doc, previous, blend, "a")?;
                    connect(&mut doc, end, blend, "b")?;
                    End::new(blend, "colour")
                }
            };
        }
        if row.kind == Role::Colour && use_base_alpha && !sources.contains_key("opacity") {
            sources.insert("opacity", End::new(node, "alpha"));
        }
        sources.insert(port, end);
    }
    for (port, from) in sources {
        connect(&mut doc, from, surface, port)?;
    }
    let tidy = doc.graph().tidy(&[]);
    apply(&mut doc, tidy)?;
    let graph = doc.graph().clone();
    graph.compile().map_err(|e| e.to_string())?;
    Ok(graph)
}

fn apply(doc: &mut Document, op: Op) -> Result<(), String> {
    doc.apply(&op).map(|_| ()).map_err(|e| e.to_string())
}

fn add(doc: &mut Document, kind: Kind) -> Result<NodeId, String> {
    let id = doc.graph().next_id();
    apply(doc, Op::Add { kind, at: [0.0; 2] })?;
    Ok(id)
}

fn connect(doc: &mut Document, from: End, node: NodeId, input: &str) -> Result<(), String> {
    apply(
        doc,
        Op::Connect {
            from,
            to: End::new(node, input),
        },
    )
}

fn set(doc: &mut Document, node: NodeId, input: &str, value: Value) -> Result<(), String> {
    apply(
        doc,
        Op::Value {
            node,
            input: input.into(),
            value,
        },
    )
}

fn place(doc: &mut Document, node: NodeId, tile: Tile, detail: bool) -> Result<(), String> {
    if detail {
        set(doc, node, "tiling", Value::Uv(tile.times))?;
    }
    let mut from = None;
    if !detail && tile.times != [1.0; 2] {
        let scale = add(doc, Kind::Scroll)?;
        set(doc, scale, "speed", Value::Uv([0.0; 2]))?;
        set(doc, scale, "tiling", Value::Uv(tile.times))?;
        from = Some(End::new(scale, "uv"));
    }
    if tile.from != [0.0; 2] {
        let shift = add(doc, Kind::Distort)?;
        set(doc, shift, "by", Value::Number(1.0))?;
        let amount = if detail {
            std::array::from_fn(|i| {
                if tile.times[i] == 0.0 {
                    0.0
                } else {
                    tile.from[i] / tile.times[i]
                }
            })
        } else {
            tile.from
        };
        set(doc, shift, "amount", Value::Uv(amount))?;
        if let Some(at) = from {
            connect(doc, at, shift, "uv")?;
        }
        from = Some(End::new(shift, "uv"));
    }
    if let Some(at) = from {
        connect(doc, at, node, "uv")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn material_roles_distinguish_shine_from_the_reflection_cube() {
        assert_eq!(Role::from_slot("Reflection map"), None);
        assert_eq!(Role::from_slot("Reflection mask map"), Some(Role::Shine));
        assert_eq!(Role::from_slot("Specular map 2"), Some(Role::Shine));
        assert_eq!(
            Role::from_slot("Self-illumination detail map"),
            Some(Role::Glow)
        );
    }

    #[test]
    fn draft_material_draws_every_picture_and_repeats_the_tiled_map() {
        let roles = [
            Role::Colour,
            Role::Bumps,
            Role::Detail,
            Role::Shine,
            Role::Glow,
            Role::Opacity,
        ];
        let paths: Vec<_> = roles
            .iter()
            .map(|role| format!("bitm:mine/{}", role.id()))
            .collect();
        let rows: Vec<_> = roles
            .iter()
            .enumerate()
            .map(|(slot, &kind)| MaterialRow {
                role: kind.id().into(),
                target: Target::Bitmap {
                    bitmap: paths[slot].clone(),
                    image: 0,
                    package: None,
                },
                slot,
                kind,
                tile: kind == Role::Bumps,
                uv: (kind == Role::Bumps).then_some(Tile {
                    times: [2.0, 3.0],
                    from: [0.25, 0.5],
                }),
            })
            .collect();
        let graph = surface_graph(&rows, &paths, "Sample", Cover::CutOut).unwrap();
        let program = graph.compile().unwrap();
        assert_eq!(program.pictures.len(), roles.len());
        assert!(
            program
                .pictures
                .iter()
                .any(|p| p.path == "mine/bumps" && p.repeat)
        );
        assert!(graph.nodes.iter().any(|node| node.kind == Kind::Scroll));
        assert!(graph.nodes.iter().any(|node| node.kind == Kind::Distort));
        assert_eq!(graph_rows(&graph).len(), roles.len());
    }
}
