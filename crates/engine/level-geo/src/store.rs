//! A structure's `wgeo` tag read from its map file into a [`LevelGeo`]
//! (docs/engine/wide-geometry.md, "The `wgeo` tag" and "What the guest
//! keeps"), and the sections a reader of the map file takes from it.
//!
//! [`structure_geo`] finds the `wgeo` tag whose root names a BSP's scenario
//! structure slot, admits it ([`GeoCaps::BUILT`]), decodes its render block
//! and holds it to the `sbsp`'s part table ([`check_guest_parts`]).
//! `native_render::load::wide_geometry` is this for the world's load;
//! [`StructureSections`] is it for the readers that take a section in
//! retail form (the lightmap bake's scene, Studio's geometry tools,
//! `structure-import`, the debug views).

use std::borrow::Cow;
use std::io::{Read, Seek};

use map::{Map, RawPointer, ResourceFile, TagId};
use tags::geometry::{RawSource, Section, TagView};
use tags::structure::{GeometryHeader, StructureRender};

use crate::limits::GeoCaps;
use crate::render::WideSection;
use crate::{shared, wgeo};
use crate::LevelGeo;

pub type Error = Box<dyn std::error::Error + Send + Sync>;

/// Largest `wgeo` render block read, checked before reading.
pub const MAX_RENDER_BLOCK: u32 = 1 << 30;

/// Parts a guest layer item can name: it names a part by the low byte of
/// its render argument, so a wide section has at most this many
/// (docs/engine/wide-geometry.md, "Rules and limits").
pub const GUEST_PARTS: usize = 0x100;

/// The scenario's structure BSPs in slot order (`scnr+0x210`, the BSP at
/// `+0x14`).
pub fn scenario_bsps<R: Read + Seek>(map: &mut Map<R>) -> Result<Vec<TagId>, Error> {
    let scenario = map.scenario().ok_or("no scenario")?.clone();
    let location = scenario.location.ok_or("the scenario has no payload")?;
    let bytes = map.read_tag_bytes(scenario.id)?;
    Ok(tags::structure::scenario_bsp_ids(&TagView::new(&bytes, location.address))?)
}

/// What owns section `index` of a structure of `clusters` clusters: the
/// clusters in index order, then the instanced definitions.
pub fn owner_name(clusters: usize, index: usize) -> String {
    match index.checked_sub(clusters) {
        None => format!("cluster {index}"),
        Some(d) => format!("instanced definition {d}"),
    }
}

/// The root of `wgeo` tag `id`.
fn root<R: Read + Seek>(map: &mut Map<R>, id: TagId) -> Result<wgeo::Root, Error> {
    let tag = map.tag(id)?.clone();
    let location = tag.location.ok_or("the tag has no payload")?;
    let bytes = map.read_tag_bytes(id)?;
    let view = TagView::new(&bytes, location.address);
    Ok(wgeo::Root::decode(view.at(0, wgeo::SIZE)?)?)
}

/// The admitted root of the `wgeo` tag that names BSP `bsp`'s scenario
/// structure slot and places a render block, with the name errors about it
/// carry (`map NAME: the wgeo tag of structure N`). `None` when no tag
/// names the slot or the tag places no render block.
fn wide_root<R: Read + Seek>(map: &mut Map<R>, bsp: TagId) -> Result<Option<(wgeo::Root, String)>, Error> {
    let ids: Vec<TagId> = map.tags().iter().filter(|t| t.group.0 == wgeo::GROUP).map(|t| t.id).collect();
    if ids.is_empty() {
        return Ok(None);
    }
    let name = map.header().name.clone();
    let slot = scenario_bsps(map)?
        .iter()
        .position(|&id| id == bsp)
        .ok_or_else(|| format!("map {name}: BSP {:#010x} is not a scenario structure", bsp.0))?;
    let mut found = None;
    for id in ids {
        let root = root(map, id).map_err(|e| format!("map {name}: wgeo tag {:#010x}: {e}", id.0))?;
        if usize::try_from(root.structure).ok() != Some(slot) {
            continue;
        }
        if found.is_some() {
            return Err(format!("map {name}: two wgeo tags name structure {slot}").into());
        }
        found = Some(root);
    }
    let Some(root) = found else { return Ok(None) };
    let what = format!("map {name}: the wgeo tag of structure {slot}");
    root.admit(&GeoCaps::BUILT).map_err(|e| format!("{what} is refused ({e})"))?;
    if root.render == wgeo::RawRef::NONE {
        return Ok(None);
    }
    Ok(Some((root, what)))
}

/// Where a run of the shared block lies; `None` when it is not all inside.
fn shared_run(root: &wgeo::Root, at: u32, len: u32) -> Option<RawPointer> {
    if at.checked_add(len)? > root.shared.size {
        return None;
    }
    let mut pointer = RawPointer::decode(root.shared.offset)?;
    pointer.offset = pointer.offset.checked_add(at)?;
    Some(pointer)
}

/// The bytes of BSP `bsp`'s render block, a shared one joined, for a
/// reader that takes the block rather than its sections (the package's
/// geometry hash). `None` when the structure's sections are the `sbsp`'s
/// own ([`structure_geo`]'s `None`).
pub fn render_block<R: Read + Seek>(map: &mut Map<R>, bsp: TagId) -> Result<Option<Vec<u8>>, Error> {
    let Some((root, what)) = wide_root(map, bsp)? else { return Ok(None) };
    let mut local = |pointer: Option<RawPointer>, len: u32| -> Result<Vec<u8>, Error> {
        match pointer {
            Some(RawPointer { file: ResourceFile::Local, offset }) => Ok(map.read_file_range(offset.into(), len.into())?),
            _ => Err(format!("{what}: a render block is not in the map's own file").into()),
        }
    };
    let bytes = local(RawPointer::decode(root.render.offset), root.render.size)?;
    if root.shared == wgeo::RawRef::NONE {
        return Ok(Some(bytes));
    }
    shared::join(&bytes, MAX_RENDER_BLOCK, |at, len| local(shared_run(&root, at, len), len)).map(Some)
}

/// The refusal a writer of `sbsp` sections gives on a wide structure, which
/// has none to write (docs/engine/wide-geometry.md, "What the guest keeps").
pub const WIDE_WRITE_REFUSAL: &str = "the map is a wide twin: this structure's sections are in its wgeo tag, and only the sbsp's sections are written";

/// The wide geometry of BSP `bsp`: the map's `wgeo` tag whose root names
/// `bsp`'s scenario structure slot (`wgeo::Root::structure`), its render
/// block decoded under the tag's limits. `None` when no tag names the slot
/// or the tag places no render block: the structure's sections are the
/// `sbsp`'s own. A tag that places a block this build has no reader for
/// ([`GeoCaps::BUILT`], "Admission"), two tags for one slot, a root or
/// block that does not read, or a block the `sbsp`'s part table disagrees
/// with ([`check_guest_parts`]) is an error naming the map, the structure
/// and the section.
pub fn structure_geo<R: Read + Seek>(
    map: &mut Map<R>,
    raw: &mut dyn RawSource,
    bsp: TagId,
) -> Result<Option<LevelGeo>, Error> {
    let Some((root, what)) = wide_root(map, bsp)? else { return Ok(None) };
    if root.render.size > MAX_RENDER_BLOCK {
        return Err(format!("{what}: the render block's {} bytes exceed the read budget", root.render.size).into());
    }
    let pointer = RawPointer::decode(root.render.offset).ok_or_else(|| format!("{what}: the render block has no pointer"))?;
    let bytes = raw
        .read_raw(pointer, root.render.size)
        .map_err(|e| format!("{what}: the render block does not read ({e})"))?;
    let bytes = if root.shared == wgeo::RawRef::NONE {
        bytes
    } else {
        shared::join(&bytes, MAX_RENDER_BLOCK, |at, len| {
            let pointer = shared_run(&root, at, len).ok_or_else(|| format!("{what}: a run leaves the shared block"))?;
            raw.read_raw(pointer, len)
                .map_err(|e| Error::from(format!("{what}: the shared block does not read ({e})")))
        })?
    };
    let sections = wgeo::decode_render(&bytes, &root.limits).map_err(|e| format!("{what}: {e}"))?;
    if u32::try_from(sections.len()).ok() != Some(root.section_count) {
        return Err(format!(
            "{what}: the render block holds {} sections, the root says {}",
            sections.len(),
            root.section_count
        )
        .into());
    }
    let geo = LevelGeo { limits: root.limits, sections };
    let structure = StructureRender::read(map, bsp).map_err(|e| format!("{what}: the sbsp does not read ({e})"))?;
    let headers: Vec<&GeometryHeader> = structure
        .clusters
        .iter()
        .map(|c| &c.geometry)
        .chain(structure.instance_definitions.iter().map(|d| &d.geometry))
        .collect();
    let mut guest = Vec::with_capacity(headers.len());
    for (i, header) in headers.into_iter().enumerate() {
        let parts = header
            .load(raw, None)
            .map_err(|e| format!("{what}: {}'s part table does not read ({e})", owner_name(structure.clusters.len(), i)))?
            .map_or(0, |s| s.parts.len());
        guest.push(parts);
    }
    check_guest_parts(&geo, &guest, structure.clusters.len(), &what)?;
    Ok(Some(geo))
}

/// The part-count check of "What the guest keeps": the render block holds
/// one section per owner the `sbsp` has (`guest`, each owner's part count
/// in its guest part table, clusters first), each with the guest table's
/// part count, and none with more parts than a guest layer item names
/// ([`GUEST_PARTS`]). `what` names the map and the structure.
pub fn check_guest_parts(geo: &LevelGeo, guest: &[usize], clusters: usize, what: &dyn std::fmt::Display) -> Result<(), Error> {
    if geo.sections.len() != guest.len() {
        return Err(format!(
            "{what}: the render block holds {} sections, the sbsp has {} ({clusters} clusters, {} instanced definitions)",
            geo.sections.len(),
            guest.len(),
            guest.len().saturating_sub(clusters)
        )
        .into());
    }
    for (i, (s, &parts)) in geo.sections.iter().zip(guest).enumerate() {
        let owner = owner_name(clusters, i);
        if s.parts.len() > GUEST_PARTS {
            return Err(format!(
                "{what}: {owner}'s wide section has {} parts, past the {GUEST_PARTS} a guest layer item names by a byte",
                s.parts.len()
            )
            .into());
        }
        if s.parts.len() != parts {
            return Err(format!(
                "{what}: {owner}'s guest part table holds {parts} parts, its wide section {}",
                s.parts.len()
            )
            .into());
        }
    }
    Ok(())
}

/// One structure's sections as a reader of the map file takes them: the
/// `wgeo` render block's when the map has one for the structure
/// ([`structure_geo`]), in retail form ([`WideSection::to_retail`]), else
/// each owner's `sbsp` geometry block (`GeometryHeader::load`).
///
/// [`WideSection::to_retail`]: crate::WideSection::to_retail
pub struct StructureSections {
    wide: Option<LevelGeo>,
    clusters: usize,
}

impl StructureSections {
    /// The sections of BSP `bsp`, read once for every owner.
    pub fn read<R: Read + Seek>(map: &mut Map<R>, raw: &mut dyn RawSource, bsp: TagId) -> Result<Self, Error> {
        let wide = structure_geo(map, raw, bsp)?;
        let clusters = match &wide {
            Some(_) => StructureRender::read(map, bsp)?.clusters.len(),
            None => 0,
        };
        Ok(Self { wide, clusters })
    }

    /// A structure with no `wgeo` tag: every section is the `sbsp`'s.
    pub fn retail() -> Self {
        Self { wide: None, clusters: 0 }
    }

    /// A structure of `clusters` clusters whose sections are `geo`'s
    /// (clusters in index order, then the instanced definitions), as
    /// [`Self::read`] holds a `wgeo` render block: for a reader that has
    /// the store already, and for tests of a reader's wide path with no
    /// map file.
    pub fn from_wide(geo: LevelGeo, clusters: usize) -> Self {
        Self { wide: Some(geo), clusters }
    }

    /// The structure's wide geometry, when it has a `wgeo` render block.
    pub fn wide(&self) -> Option<&LevelGeo> {
        self.wide.as_ref()
    }

    /// Instanced definition `index`'s opaque-vertex count, which sizes a
    /// placement's lightmap bucket run: the section info's `u16` at `+0xc`
    /// of `header`, its geometry header, on a retail structure; its wide
    /// section's `u32` on a wide one ([`WideSection::opaque_vertices`]),
    /// since the twin zeroes the `sbsp`'s. `None` when the render block has
    /// no section for the definition.
    ///
    /// [`WideSection::opaque_vertices`]: crate::WideSection::opaque_vertices
    pub fn opaque_vertices(&self, index: usize, header: &GeometryHeader) -> Option<usize> {
        match &self.wide {
            Some(geo) => {
                let s = geo.sections.get(self.clusters.checked_add(index)?)?;
                usize::try_from(s.opaque_vertices).ok()
            }
            None => Some(usize::from(header.info.unknown_0c)),
        }
    }

    /// Cluster `index`'s section, `header` its geometry header.
    pub fn cluster(
        &self,
        index: usize,
        header: &GeometryHeader,
        raw: &mut dyn RawSource,
        materials: Option<usize>,
    ) -> tags::Result<Option<Section>> {
        self.load(index, header, raw, materials)
    }

    /// Instanced definition `index`'s section, `header` its geometry header.
    pub fn definition(
        &self,
        index: usize,
        header: &GeometryHeader,
        raw: &mut dyn RawSource,
        materials: Option<usize>,
    ) -> tags::Result<Option<Section>> {
        self.load(self.clusters + index, header, raw, materials)
    }

    /// Cluster `index`'s section at its full width, for a reader that needs
    /// no retail form: a room of more than 65,535 vertices has none.
    pub fn wide_cluster(
        &self,
        index: usize,
        header: &GeometryHeader,
        raw: &mut dyn RawSource,
        materials: Option<usize>,
    ) -> tags::Result<Option<Cow<'_, WideSection>>> {
        self.load_wide(index, header, raw, materials)
    }

    /// Instanced definition `index`'s section at its full width
    /// ([`Self::wide_cluster`]).
    pub fn wide_definition(
        &self,
        index: usize,
        header: &GeometryHeader,
        raw: &mut dyn RawSource,
        materials: Option<usize>,
    ) -> tags::Result<Option<Cow<'_, WideSection>>> {
        self.load_wide(self.clusters + index, header, raw, materials)
    }

    fn load_wide(
        &self,
        section: usize,
        header: &GeometryHeader,
        raw: &mut dyn RawSource,
        materials: Option<usize>,
    ) -> tags::Result<Option<Cow<'_, WideSection>>> {
        let Some(geo) = &self.wide else {
            return Ok(header.load(raw, materials)?.map(|s| Cow::Owned(WideSection::from_retail(&s))));
        };
        let s = geo
            .sections
            .get(section)
            .ok_or(tags::Error::Invalid("the wgeo render block has no section for this owner"))?;
        if s.is_empty() {
            return Ok(None);
        }
        if let Some(n) = materials
            && s.parts.iter().any(|p| p.material != u16::MAX && usize::from(p.material) >= n)
        {
            return Err(tags::Error::Invalid("part material outside the material block"));
        }
        Ok(Some(Cow::Borrowed(s)))
    }

    fn load(
        &self,
        section: usize,
        header: &GeometryHeader,
        raw: &mut dyn RawSource,
        materials: Option<usize>,
    ) -> tags::Result<Option<Section>> {
        let Some(geo) = &self.wide else {
            return header.load(raw, materials);
        };
        let s = geo
            .sections
            .get(section)
            .ok_or(tags::Error::Invalid("the wgeo render block has no section for this owner"))?;
        let Some(s) = s.to_retail()? else { return Ok(None) };
        if let Some(n) = materials
            && s.parts.iter().any(|p| p.material != u16::MAX && usize::from(p.material) >= n)
        {
            return Err(tags::Error::Invalid("part material outside the material block"));
        }
        Ok(Some(s))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limits::GeoLimits;
    use crate::render::{WidePart, WideSection};

    fn section(parts: usize) -> WideSection {
        WideSection {
            vertex_count: 0,
            streams: Vec::new(),
            indices: Vec::new(),
            parts: (0..parts)
                .map(|_| WidePart {
                    kind: 2,
                    flags: 0,
                    material: 0,
                    first_index: 0,
                    index_count: 0,
                    first_subpart: 0,
                    subpart_count: 0,
                    raw: Vec::new(),
                })
                .collect(),
            subparts: Vec::new(),
            opaque_vertices: 0,
        }
    }

    fn geo(parts: &[usize]) -> LevelGeo {
        LevelGeo {
            limits: GeoLimits::RETAIL,
            sections: parts.iter().map(|&n| section(n)).collect(),
        }
    }

    #[test]
    fn a_room_past_retails_vertices_is_read_at_its_full_width() {
        let mut room = section(1);
        room.vertex_count = 70_000;
        room.indices = vec![0, 1, 69_999];
        room.parts[0].flags = tags::geometry::PART_FLAG_TRIANGLE_LIST;
        room.parts[0].index_count = 3;
        let held = StructureSections::from_wide(LevelGeo { limits: GeoLimits::RETAIL, sections: vec![room, section(0)] }, 1);
        struct Nothing;
        impl RawSource for Nothing {
            fn read_raw(&mut self, _: RawPointer, _: u32) -> tags::Result<Vec<u8>> {
                Err(tags::Error::Invalid("nothing is read"))
            }
        }
        let header = GeometryHeader {
            info: tags::structure::SectionInfo::decode(&[0; 0x28]).unwrap(),
            block: tags::geometry::GeometryBlockInfo {
                block: None,
                block_size: 0,
                section_size: 0,
                resource_size: 0,
                resources: Vec::new(),
                owner: TagId::NULL,
                runtime_block_offset: 0,
                runtime_loaded: 0,
                unknown_1f: 0,
                runtime_cache_handle: u32::MAX,
            },
            embedded_section: None,
        };
        assert!(held.cluster(0, &header, &mut Nothing, Some(1)).is_err(), "retail has no form for it");
        let s = held.wide_cluster(0, &header, &mut Nothing, Some(1)).unwrap().unwrap();
        assert_eq!(s.part_triangles(&s.parts[0]).unwrap(), [[0, 1, 69_999]]);
        assert!(held.wide_definition(0, &header, &mut Nothing, Some(1)).unwrap().is_none(), "nothing in it");
        assert!(held.wide_cluster(0, &header, &mut Nothing, Some(0)).is_err(), "a material the map lacks");
    }

    #[test]
    fn a_part_count_the_guest_table_disagrees_with_is_refused_by_name() {
        let what = "map test: the wgeo tag of structure 0";
        assert!(check_guest_parts(&geo(&[3, 0, 2]), &[3, 0, 2], 2, &what).is_ok());
        let e = check_guest_parts(&geo(&[3, 0, 2]), &[3, 0, 1], 2, &what).unwrap_err();
        assert_eq!(
            e.to_string(),
            "map test: the wgeo tag of structure 0: instanced definition 0's guest part table holds 1 parts, its wide section 2"
        );
        let e = check_guest_parts(&geo(&[3, 4]), &[3, 1], 2, &what).unwrap_err();
        assert_eq!(e.to_string(), "map test: the wgeo tag of structure 0: cluster 1's guest part table holds 1 parts, its wide section 4");
        let e = check_guest_parts(&geo(&[3]), &[3, 1], 2, &what).unwrap_err();
        assert_eq!(
            e.to_string(),
            "map test: the wgeo tag of structure 0: the render block holds 1 sections, the sbsp has 2 (2 clusters, 0 instanced definitions)"
        );
    }

    #[test]
    fn a_wide_section_past_256_parts_is_refused_by_name() {
        let what = "map test: the wgeo tag of structure 1";
        assert!(check_guest_parts(&geo(&[GUEST_PARTS]), &[GUEST_PARTS], 1, &what).is_ok());
        let e = check_guest_parts(&geo(&[1, GUEST_PARTS + 1]), &[1, GUEST_PARTS + 1], 2, &what).unwrap_err();
        assert_eq!(
            e.to_string(),
            "map test: the wgeo tag of structure 1: cluster 1's wide section has 257 parts, past the 256 a guest layer item names by a byte"
        );
    }
}
