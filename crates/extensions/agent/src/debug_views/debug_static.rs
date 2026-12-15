//! Line geometry from the loaded scenario and active structure BSP.
//! Field layouts are in tags' sbsp definition and the H2 scenario writer in
//! h1_campaign/src/scenario.rs (trigger_volumes and the kill-trigger list).
//! Starting locations and netgame flags are `map::scenario_layout`'s
//! blocks; the nav lines are the BSP's pathfinding links
//! (`tags::pathfinding`, docs/formats/tags/pathfinding.md).
use std::collections::HashSet;
use std::io::{Read, Seek};

use agent_proto::debug::View;
use level_geo::store::StructureSections;
use map::{FourCC, Map, TagId};
use tags::collision::{BSP_STRIDES, Bsp};
use map::scenario_layout::{self as layout, BlockKind};
use tags::geometry::{RawSource, Section, TagView};
use tags::pathfinding::{Link as NavLink, PathfindingData};
use tags::structure::{
    GeometryHeader, InstancedGeometryDefinition, InstancedGeometryInstance, StructureRender,
};
use tags::wire::TagBlock;
use tags::{Error, Result};

type Point = [f32; 3];
type Edge = [Point; 2];

// Separate from the per-image draw budget. One cache is built per active BSP.
const MAX_LINES: usize = 131_072;
// Referenced by signed 16-bit scenario/BSP indices. Bound the eager
// allocations in the existing tag readers before handing them a descriptor.
const MAX_ROWS: u32 = i16::MAX as u32 + 1;
const MAX_DECODE_BYTES: u64 = 128 << 20;
// Includes transforms yielding non-finite coordinates, which do not fill
// an output slot and would otherwise evade the line limit.
const MAX_PLACED_LINES: usize = 4 * MAX_LINES;

const INVISIBLE: u8 = 1 << 1; // docs/games/h1/assets/map-format.md, collision surface flags

/// Static debug edges for one map's active BSP.
#[derive(Clone, Default)]
pub struct StaticViews {
    pub(super) geometry_edges: Vec<Edge>,
    pub(super) triggers: Vec<Edge>,
    pub(super) kill_volumes: Vec<Edge>,
    pub(super) barriers: Vec<Edge>,
    pub(super) collision: Vec<Edge>,
    pub(super) spawns: Vec<Edge>,
    pub(super) flags: Vec<Edge>,
    pub(super) nav: Vec<Edge>,
    /// The structure BSP's datum, and how many of `collision` and
    /// `barriers` (their first ones) are its level collision rather than
    /// its instances': what a live collision commit replaces
    /// ([`Self::replace_structure`]).
    pub(super) structure: Option<u32>,
    structure_lines: (usize, usize),
    errors: Vec<(View, String)>,
}

impl StaticViews {
    /// Read the scenario and the BSP at its scenario index. Each view records
    /// its own decode failure after the scenario has been opened.
    pub fn build<R: Read + Seek>(
        map: &mut Map<R>,
        raw: &mut dyn RawSource,
        bsp: usize,
    ) -> Result<Self> {
        let scenario = map.scenario().ok_or(Error::Invalid("no scenario"))?.id;
        let (bytes, base) = payload(map, scenario)?;
        let scenario = TagView::new(&bytes, base);
        let mut out = Self::default();
        out.volumes(&scenario);
        out.markers(&scenario);
        let structure = (|| {
            let bsps = rows(&scenario, 0x210, 0x44)?;
            let row = bsps
                .get(bsp)
                .ok_or(Error::Invalid("no such scenario BSP"))?;
            let id = TagId(u32_at(row, 0x14));
            if map.tag(id)?.group != FourCC(*b"sbsp") {
                return Err(Error::Invalid("scenario BSP has the wrong class"));
            }
            let (bytes, base) = payload(map, id)?;
            Ok((id, bytes, base))
        })();
        match structure {
            Ok((id, bytes, base)) => {
                // A wide twin's sections are in the structure's `wgeo` tag
                // (docs/engine/wide-geometry.md, "What the guest keeps").
                let sections = StructureSections::read(map, raw, id).map_err(|e| e.to_string());
                out.structure(id, &bytes, base, raw, sections);
                match PathfindingData::read(map, id) {
                    Ok(Some(pf)) => out.nav = nav_edges(&pf.vertices, &pf.links),
                    Ok(None) => out.failed(
                        &[View::Nav],
                        &Error::Invalid("this BSP has no AI pathfinding data"),
                    ),
                    Err(error) => out.failed(&[View::Nav], &error),
                }
            }
            Err(error) => out.failed(
                &[
                    View::GeometryEdges,
                    View::CollisionGeometry,
                    View::InvisibleBarriers,
                    View::Nav,
                ],
                &error,
            ),
        }
        Ok(out)
    }

    pub(super) fn refusal(&self, view: View) -> Option<&str> {
        self.errors
            .iter()
            .find(|(v, _)| *v == view)
            .map(|(_, message)| message.as_str())
    }

    fn failed(&mut self, views: &[View], error: &Error) {
        for &view in views {
            self.errors.push((view, error.to_string()));
        }
    }

    fn volumes(&mut self, scenario: &TagView<'_>) {
        let volumes = match rows(scenario, 0x108, 0x44) {
            Ok(rows) => rows,
            Err(error) => {
                self.failed(&[View::TriggerVolumes, View::KillVolumes], &error);
                return;
            }
        };
        for row in &volumes {
            if self.triggers.len() + 12 > MAX_LINES {
                break;
            }
            self.triggers.extend(volume(row));
        }
        match rows(scenario, 0x230, 2) {
            Ok(indices) => {
                let mut seen = HashSet::new();
                for row in indices {
                    if self.kill_volumes.len() + 12 > MAX_LINES {
                        break;
                    }
                    let i = u16::from_le_bytes([row[0], row[1]]);
                    if let Some(volume_row) = volumes.get(usize::from(i))
                        && seen.insert(i)
                    {
                        self.kill_volumes.extend(volume(volume_row));
                    }
                }
            }
            Err(error) => self.failed(&[View::KillVolumes], &error),
        }
    }

    /// The starting locations and netgame flags, each as a small glyph at
    /// its position turned to its facing.
    fn markers(&mut self, scenario: &TagView<'_>) {
        for (kind, view) in [
            (BlockKind::StartingLocations, View::SpawnPoints),
            (BlockKind::NetgameFlags, View::NetgameFlags),
        ] {
            let block = layout::block(kind);
            let rows = match rows(scenario, block.offset as usize, block.stride as usize) {
                Ok(rows) => rows,
                Err(error) => {
                    self.failed(&[view], &error);
                    continue;
                }
            };
            let out = if view == View::SpawnPoints { &mut self.spawns } else { &mut self.flags };
            for row in rows {
                if out.len() + 16 > MAX_LINES {
                    break;
                }
                let position: Point = std::array::from_fn(|i| f32::from_bits(u32_at(row, 4 * i)));
                let facing = f32::from_bits(u32_at(row, 0xc));
                out.extend(if view == View::SpawnPoints {
                    spawn_glyph(position, facing)
                } else {
                    flag_glyph(position, facing)
                });
            }
        }
    }

    fn structure(
        &mut self,
        id: TagId,
        bytes: &[u8],
        base: u32,
        raw: &mut dyn RawSource,
        sections: std::result::Result<StructureSections, String>,
    ) {
        self.structure = Some(id.0);
        let view = TagView::new(bytes, base);
        if let Err(error) = self
            .structure_collision(&view)
            .and_then(|()| self.instance_collision(&view))
        {
            self.collision.clear();
            self.barriers.clear();
            self.failed(&[View::CollisionGeometry, View::InvisibleBarriers], &error);
        }
        let sections = match sections {
            Ok(sections) => sections,
            Err(error) => {
                self.geometry_edges.clear();
                self.errors.push((View::GeometryEdges, error));
                return;
            }
        };
        let render = [0x9c, 0x138, 0x140]
            .into_iter()
            .try_for_each(|at| descriptor(&view, at).map(|_| ()))
            .and_then(|()| StructureRender::decode(id, &TagView::new(bytes, base)))
            .and_then(|bsp| self.drawn_parts(&bsp, &sections, raw));
        if let Err(error) = render {
            self.geometry_edges.clear();
            self.failed(&[View::GeometryEdges], &error);
        }
    }

    fn structure_collision(&mut self, view: &TagView<'_>) -> Result<()> {
        // sbsp+0x14 is a block of one eight-block collision BSP. Checking
        // the count first avoids repeatedly decoding aliased child arrays.
        let root = descriptor(view, 0x14)?;
        match root.count {
            0 => return Ok(()),
            1 => {}
            _ => return Err(Error::Invalid("expected one structure collision BSP")),
        }
        let at = payload_offset(view, root.address)?;
        let mut bytes_left = MAX_DECODE_BYTES;
        let mesh = CollisionMesh::read(view, at, &mut bytes_left)?;
        self.structure_lines = (mesh.all.len(), mesh.invisible.len());
        self.collision = mesh.all;
        self.barriers = mesh.invisible;
        Ok(())
    }

    /// The structure's level collision lines replaced by `bsp`'s, its
    /// instances' kept: what the game reads after a live collision commit
    /// (`edit.collision.commit`, docs/apps/studio/realtime-edits.md,
    /// "Collision"), which the map file these were built from does not
    /// hold.
    pub(super) fn replace_structure(&mut self, bsp: &Bsp) {
        let mesh = CollisionMesh::of(bsp);
        let (all, invisible) = self.structure_lines;
        let keep_all = self.collision.split_off(all.min(self.collision.len()));
        let keep_invisible = self.barriers.split_off(invisible.min(self.barriers.len()));
        self.structure_lines = (mesh.all.len(), mesh.invisible.len());
        self.collision = mesh.all;
        self.collision.extend(keep_all);
        self.collision.truncate(MAX_LINES);
        self.barriers = mesh.invisible;
        self.barriers.extend(keep_invisible);
        self.barriers.truncate(MAX_LINES);
    }

    fn instance_collision(&mut self, view: &TagView<'_>) -> Result<()> {
        let definitions = descriptor(view, 0x138)?;
        descriptor(view, 0x140)?;
        let count = definitions.count as usize;
        let placements = InstancedGeometryInstance::placements(view, count)?;
        if placements.is_empty() {
            return Ok(());
        }
        view.range(
            definitions.address,
            u64::from(definitions.count) * InstancedGeometryDefinition::SIZE as u64,
        )?;
        let base = payload_offset(view, definitions.address)?;
        let mut grouped = vec![Vec::new(); count];
        for instance in &placements {
            grouped[instance.definition as usize].push(instance);
        }
        let mut bytes_left = MAX_DECODE_BYTES;
        let mut work = MAX_PLACED_LINES;
        for (i, placements) in grouped.iter().enumerate().filter(|(_, p)| !p.is_empty()) {
            if self.collision.len() == MAX_LINES && self.barriers.len() == MAX_LINES {
                break;
            }
            // docs/engine/sim-collision/collision-queries.md, entry E: the per-definition
            // collision test receives the eight-block descriptor at +0x70.
            let at = base + i * InstancedGeometryDefinition::SIZE + 0x70;
            let mesh = CollisionMesh::read(view, at, &mut bytes_left)?;
            for instance in placements {
                let transform = |p| instance.transform(p);
                place(
                    &mut self.collision,
                    &mesh.all,
                    MAX_LINES,
                    &mut work,
                    &transform,
                )?;
                place(
                    &mut self.barriers,
                    &mesh.invisible,
                    MAX_LINES,
                    &mut work,
                    &transform,
                )?;
            }
        }
        Ok(())
    }

    fn drawn_parts(
        &mut self,
        bsp: &StructureRender,
        sections: &StructureSections,
        raw: &mut dyn RawSource,
    ) -> Result<()> {
        let material_count = Some(bsp.material_count as usize);
        let mut bytes_left = MAX_DECODE_BYTES;
        let mut work = MAX_PLACED_LINES;
        let mut read = |definition: bool, index: usize, header: &GeometryHeader| -> Result<Option<Vec<Edge>>> {
            // Distinct headers may reference the same (potentially large) raw resource.
            if header.block.block.is_some() {
                charge_bytes(&mut bytes_left, u64::from(header.block.block_size))?;
            }
            let section = if definition {
                sections.definition(index, header, raw, material_count)?
            } else {
                sections.cluster(index, header, raw, material_count)?
            };
            section.as_ref().map(render_edges).transpose()
        };
        for (ci, cluster) in bsp.clusters.iter().enumerate() {
            if self.geometry_edges.len() == MAX_LINES {
                return Ok(());
            }
            if let Some(mesh) = read(false, ci, &cluster.geometry)? {
                place(
                    &mut self.geometry_edges,
                    &mesh,
                    MAX_LINES,
                    &mut work,
                    &|p| p,
                )?;
            }
        }
        // Load a definition once for all placements that reference it, and
        // drop its resources before loading the next definition.
        let mut grouped = vec![Vec::new(); bsp.instance_definitions.len()];
        for instance in &bsp.instances {
            grouped[instance.definition as usize].push(instance);
        }
        for (di, (definition, placements)) in bsp.instance_definitions.iter().zip(grouped).enumerate() {
            if !placements.is_empty()
                && let Some(mesh) = read(true, di, &definition.geometry)?
            {
                for instance in placements {
                    if self.geometry_edges.len() == MAX_LINES {
                        return Ok(());
                    }
                    place(
                        &mut self.geometry_edges,
                        &mesh,
                        MAX_LINES,
                        &mut work,
                        &|p| instance.transform(p),
                    )?;
                }
            }
        }
        Ok(())
    }
}

fn payload<R: Read + Seek>(map: &mut Map<R>, id: TagId) -> Result<(Vec<u8>, u32)> {
    let location = map.tag(id)?.location.ok_or(map::Error::NoTagData)?;
    if u64::from(location.size) > MAX_DECODE_BYTES {
        return Err(Error::Invalid(
            "debug geometry tag exceeds the decode budget",
        ));
    }
    Ok((map.read_tag_bytes(id)?, location.address))
}

fn payload_offset(view: &TagView<'_>, address: u32) -> Result<usize> {
    Ok(address
        .checked_sub(view.address())
        .ok_or(Error::Invalid("geometry address precedes its payload"))? as usize)
}

fn descriptor(view: &TagView<'_>, at: usize) -> Result<TagBlock> {
    let field = view.at(at, 8)?;
    let desc = TagBlock {
        count: u32_at(field, 0),
        address: u32_at(field, 4),
    };
    if desc.count > MAX_ROWS {
        return Err(Error::Invalid("debug geometry block exceeds its row limit"));
    }
    Ok(desc)
}

fn rows<'a>(view: &TagView<'a>, at: usize, stride: usize) -> Result<Vec<&'a [u8]>> {
    let block = descriptor(view, at)?;
    view.elements(block.count, block.address, stride)
}

fn charge_bytes(remaining: &mut u64, bytes: u64) -> Result<()> {
    *remaining = remaining
        .checked_sub(bytes)
        .ok_or(Error::Invalid("debug geometry exceeds the decode budget"))?;
    Ok(())
}

fn place(
    out: &mut Vec<Edge>,
    local: &[Edge],
    cap: usize,
    work: &mut usize,
    transform: &impl Fn(Point) -> Point,
) -> Result<()> {
    let count = local.len().min(cap.saturating_sub(out.len()));
    *work = work.checked_sub(count).ok_or(Error::Invalid(
        "debug geometry exceeds the placement budget",
    ))?;
    for p in &local[..count] {
        let world = p.map(transform);
        if world.as_flattened().iter().all(|n| n.is_finite()) {
            out.push(world);
        }
    }
    Ok(())
}

struct CollisionMesh {
    all: Vec<Edge>,
    invisible: Vec<Edge>,
}

impl CollisionMesh {
    fn read(view: &TagView<'_>, at: usize, bytes_left: &mut u64) -> Result<Self> {
        let fields = view.at(at, Bsp::STRUCTURE_SIZE)?;
        for (slot, stride) in BSP_STRIDES.iter().enumerate() {
            charge_bytes(
                bytes_left,
                u64::from(u32_at(fields, slot * 8)) * *stride as u64,
            )?;
        }
        let bsp = Bsp::decode_structure(view.bytes(), view.address(), at)?;
        Ok(Self::of(&bsp))
    }

    /// Every edge of `bsp` that bounds a surface, and those of them on an
    /// invisible surface.
    fn of(bsp: &Bsp) -> Self {
        let mut all = Vec::new();
        let mut invisible = Vec::new();
        // Classify a shared definition once. When a destination cache is
        // full, its later placements never traverse the local edges again.
        for edge in &bsp.edges {
            let [left, right] = [edge.left_surface, edge.right_surface].map(|s| {
                (s != u16::MAX)
                    .then(|| bsp.surfaces.get(usize::from(s)))
                    .flatten()
            });
            if left.is_none() && right.is_none() {
                continue;
            }
            let (Some(a), Some(b)) = (
                bsp.vertices.get(usize::from(edge.start_vertex)),
                bsp.vertices.get(usize::from(edge.end_vertex)),
            ) else {
                continue;
            };
            let edge = [a.point, b.point];
            if !edge.as_flattened().iter().all(|n| n.is_finite()) || edge[0] == edge[1] {
                continue;
            }
            if all.len() < MAX_LINES {
                all.push(edge);
            }
            if invisible.len() < MAX_LINES
                && [left, right]
                    .into_iter()
                    .flatten()
                    .any(|s| s.flags & INVISIBLE != 0)
            {
                invisible.push(edge);
            }
        }
        Self { all, invisible }
    }
}

fn u32_at(row: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(row[at..at + 4].try_into().expect("field in checked record"))
}

fn volume(row: &[u8]) -> Vec<Edge> {
    // The stored frame is in world space only for an unparented volume.
    // Positioned marker/parent frames need the live object's transform.
    if i16::from_le_bytes([row[4], row[5]]) >= 0 {
        return Vec::new();
    }
    let vec3 = |at| std::array::from_fn(|i| f32::from_bits(u32_at(row, at + 4 * i)));
    box_edges(vec3(0x24), vec3(0xc), vec3(0x18), vec3(0x30)).unwrap_or_default()
}

// Scenario volumes start at the origin corner. Extents are full lengths
// along forward, left and up, including for a rotated frame.
fn box_edges(origin: Point, forward: Point, up: Point, size: Point) -> Option<Vec<Edge>> {
    fn unit(v: Point) -> Option<Point> {
        let len = v[0].hypot(v[1]).hypot(v[2]);
        (len > 1e-6 && len.is_finite()).then(|| v.map(|x| x / len))
    }
    fn cross([x, y, z]: Point, [a, b, c]: Point) -> Point {
        [y * c - z * b, z * a - x * c, x * b - y * a]
    }
    if !size.into_iter().all(|v| v > 0.0 && v.is_finite()) {
        return None;
    }
    let forward = unit(forward)?;
    let left = unit(cross(unit(up)?, forward))?;
    let axes = [forward, left, cross(forward, left)];
    let mut corners = [origin; 8];
    for i in 1usize..8 {
        let axis = i.trailing_zeros() as usize;
        let from = corners[i & (i - 1)];
        corners[i] = std::array::from_fn(|k| from[k] + size[axis] * axes[axis][k]);
    }
    if !corners.as_flattened().iter().all(|v| v.is_finite()) {
        return None;
    }
    let mut edges = Vec::with_capacity(12);
    for (i, &from) in corners.iter().enumerate() {
        for bit in [1, 2, 4] {
            if i & bit == 0 {
                edges.push([from, corners[i | bit]]);
            }
        }
    }
    Some(edges)
}

/// A spawn point: a diamond on the ground, a post and an arrow along the
/// facing at chest height. Nothing for a non-finite position or facing.
fn spawn_glyph(at: Point, facing: f32) -> Vec<Edge> {
    const RADIUS: f32 = 0.25;
    const HEIGHT: f32 = 0.5;
    if !at.iter().chain([&facing]).all(|v| v.is_finite()) {
        return Vec::new();
    }
    let (s, c) = facing.sin_cos();
    let along = |d: f32, side: f32, up: f32| -> Point {
        [at[0] + c * d - s * side, at[1] + s * d + c * side, at[2] + up]
    };
    let diamond = [along(RADIUS, 0.0, 0.0), along(0.0, RADIUS, 0.0), along(-RADIUS, 0.0, 0.0), along(0.0, -RADIUS, 0.0)];
    let mut edges: Vec<Edge> = (0..4).map(|i| [diamond[i], diamond[(i + 1) % 4]]).collect();
    let top = along(0.0, 0.0, HEIGHT);
    let tip = along(2.0 * RADIUS, 0.0, HEIGHT);
    edges.push([at, top]);
    edges.push([top, tip]);
    edges.push([tip, along(1.4 * RADIUS, 0.4 * RADIUS, HEIGHT)]);
    edges.push([tip, along(1.4 * RADIUS, -0.4 * RADIUS, HEIGHT)]);
    edges
}

/// A netgame flag: a pole with a pennant flying towards the facing, and a
/// short tick on the ground along it.
fn flag_glyph(at: Point, facing: f32) -> Vec<Edge> {
    const POLE: f32 = 1.0;
    const PENNANT: f32 = 0.5;
    if !at.iter().chain([&facing]).all(|v| v.is_finite()) {
        return Vec::new();
    }
    let (s, c) = facing.sin_cos();
    let along = |d: f32, up: f32| -> Point { [at[0] + c * d, at[1] + s * d, at[2] + up] };
    let top = along(0.0, POLE);
    let low = along(0.0, POLE - PENNANT);
    let point = along(PENNANT, POLE - PENNANT / 2.0);
    vec![
        [at, top],
        [top, point],
        [point, low],
        [along(-0.25, 0.0), along(0.5, 0.0)],
    ]
}

/// One line per pathfinding link: the sector outlines, each shared edge
/// once. Links naming a missing vertex, and non-finite or empty ones, are
/// skipped.
fn nav_edges(vertices: &[Point], links: &[NavLink]) -> Vec<Edge> {
    links
        .iter()
        .filter_map(|link| {
            let a = *vertices.get(usize::from(link.vertex1))?;
            let b = *vertices.get(usize::from(link.vertex2))?;
            let edge = [a, b];
            (a != b && edge.as_flattened().iter().all(|n| n.is_finite())).then_some(edge)
        })
        .take(MAX_LINES)
        .collect()
}

fn render_edges(section: &Section) -> Result<Vec<Edge>> {
    let positions = section.vertices(None)?.positions;
    if positions.len() != section.vertex_count() {
        return Err(Error::Invalid("BSP render section has no position stream"));
    }
    let triangles = section
        .parts
        .iter()
        .filter(|p| p.is_drawn())
        .flat_map(|p| section.part_triangles(p));
    Ok(mesh_edges(&positions, triangles))
}

fn mesh_edges(positions: &[Point], triangles: impl IntoIterator<Item = [u16; 3]>) -> Vec<Edge> {
    let mut edges = Vec::new();
    let mut seen = HashSet::new();
    for [a, b, c] in triangles {
        for [i, j] in [[a, b], [b, c], [c, a]] {
            if seen.insert((i.min(j), i.max(j))) {
                edges.push([positions[usize::from(i)], positions[usize::from(j)]]);
                if edges.len() == MAX_LINES {
                    return edges;
                }
            }
        }
    }
    edges
}

#[cfg(test)]
mod tests;
