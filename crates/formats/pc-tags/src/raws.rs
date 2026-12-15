//! A tag's raw resources between the Xbox and PC forms: bitmap pixels
//! (`tags::pc_bitmap`) and geometry blocks (`tags::pc_geometry`). The tree
//! conversion of [`crate::convert`] moves fields and leaves resource bytes
//! alone; this is the step after it.
//!
//! See `docs/formats/tags/pc-layouts.md`, "Converting raw resources".
use map::FourCC;
use map_pc::PcKind;
use std::collections::HashMap;
use tags::geometry::{BlockResource, ResourceKind};
use tags::geometry_write::EncodedSection;
use tags::pc_bitmap::{self, Image};
use tags::pc_geometry::{self, Packing};
use tags::repo::{Body, Error, LooseTag, Node, Origin, RawRes, Result, Tree, Value, sha256};
use tags::{PixelFormat, TextureKind};

/// A tag whose raw resources are in the target form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resources {
    /// The tag: its tree's raws name the converted bytes (hash and
    /// length), and the fields that describe them are the target's.
    pub tag: LooseTag,
    /// Each resource the conversion made, by the `RawRes` the tree names.
    pub made: Vec<(RawRes, Vec<u8>)>,
    /// What the conversion approximated, one line each: a plain P8 image
    /// widened through the scene palette (`docs/formats/tags/pc-bitmaps.md`,
    /// "P8 on Vista").
    pub approximated: Vec<String>,
}

/// Groups whose resources differ between Xbox and PC.
pub const CONVERTED: [&[u8; 4]; 6] = [b"bitm", b"mode", b"sbsp", b"ltmp", b"PRTM", b"DECR"];

/// The bitmap group: its images' LODs are pictures, the other groups'
/// resources geometry blocks.
const BITM: FourCC = FourCC(*b"bitm");
/// The render model group, whose sections say which streams are in the
/// compression box.
const MODE: FourCC = FourCC(*b"mode");
/// `bitm +0x44`: the images block (Xbox and Vista).
const IMAGES_AT: u32 = 0x44;
/// A bitmap image element (Xbox and Vista).
const IMAGE_SIZE: u32 = 0x74;
/// Image element fields (`records::BitmapImage`).
const WIDTH_AT: usize = 0x4;
const HEIGHT_AT: usize = 0x6;
const DEPTH_AT: usize = 0x8;
const KIND_AT: usize = 0xa;
const FORMAT_AT: usize = 0xc;
const FLAGS_AT: usize = 0xe;
const MIP_COUNT_AT: usize = 0x14;
/// The three LOD pointers, then (`+0x18`) their byte lengths.
const LOD_AT: u32 = 0x1c;
const LOD_SIZE_AT: usize = 0x34;
/// `mode +0x24`: the sections block; `+0x1a` in a section: its compression
/// flags (`pc_geometry::Packing`).
const MODE_SECTIONS_AT: u32 = 0x24;
const SECTION_FLAGS_AT: usize = 0x1a;
/// The structure BSP group, whose water definitions (`sbsp +0x214`, Xbox
/// and Vista) hold a section with quad indices on the Xbox and triangle
/// indices on Vista (`pc_geometry::water_to_pc`).
const SBSP: FourCC = FourCC(*b"sbsp");
const WATER_AT: u32 = 0x214;
/// A water definition's geometry block info, from the element's start.
const WATER_BLOCK_INFO_AT: u32 = 0x10;
/// A geometry block info, from its raw pointer: block size `+4`, section
/// size `+8`, resource area size `+0xc`, the resource table `+0x10`.
const BLOCK_SIZE_AT: u32 = 0x4;
const SECTION_SIZE_AT: u32 = 0x8;
const RESOURCE_SIZE_AT: u32 = 0xc;
const RESOURCES_AT: u32 = 0x10;

/// Whether `group`'s resources differ between Xbox and PC.
pub fn converts(group: FourCC) -> bool {
    CONVERTED.iter().any(|g| group == FourCC(**g))
}

/// `tag`, already in the Xbox layout, with its `kind` resources in the
/// Xbox form. `raw` reads a resource the tree names.
pub fn to_xbox(
    tag: &LooseTag,
    kind: PcKind,
    raw: &mut dyn FnMut(&RawRes) -> Result<Vec<u8>>,
) -> Result<Resources> {
    convert(tag, kind, raw, Way::ToXbox, None)
}

/// `tag`, already in the `kind` layout, with its Xbox resources in the
/// `kind` form. `raw` reads a resource the tree names. A P8 bump or P8
/// image is refused: use [`to_pc_with_bump_palette`].
pub fn to_pc(
    tag: &LooseTag,
    kind: PcKind,
    raw: &mut dyn FnMut(&RawRes) -> Result<Vec<u8>>,
) -> Result<Resources> {
    convert(tag, kind, raw, Way::ToPc, None)
}

/// [`to_pc`], with P8 bump and P8 images widened through `bump_palette`,
/// the game's scene palette (`tags::lighting::scene_palette` of the disc's
/// `default.xbe`; `pc_bitmap::to_pc_with_bump_palette`). Each P8 image is
/// listed in [`Resources::approximated`]. `None` refuses both as
/// [`to_pc`] does.
pub fn to_pc_with_bump_palette(
    tag: &LooseTag,
    kind: PcKind,
    bump_palette: Option<&[u32; 256]>,
    raw: &mut dyn FnMut(&RawRes) -> Result<Vec<u8>>,
) -> Result<Resources> {
    convert(tag, kind, raw, Way::ToPc, bump_palette)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    ToPc,
    ToXbox,
}

/// Whose geometry block a converted section is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Owner {
    /// A `mode` section: its flags give the compression box.
    Model,
    /// An `sbsp` water definition's: its indices change too.
    Water,
    /// Any other (structure, lightmap, decorator, particle model).
    Other,
}

fn convert(
    tag: &LooseTag,
    kind: PcKind,
    raw: &mut dyn FnMut(&RawRes) -> Result<Vec<u8>>,
    way: Way,
    bump_palette: Option<&[u32; 256]>,
) -> Result<Resources> {
    let unchanged = || Resources {
        tag: tag.clone(),
        made: Vec::new(),
        approximated: Vec::new(),
    };
    let Some(tree) = tag.tree() else {
        return Ok(unchanged());
    };
    if tree.raws.is_empty() || !converts(tag.key.group) {
        return Ok(unchanged());
    }
    if kind == PcKind::Mcc {
        return Err(Error::Invalid(format!(
            "{}: MCC raw resources are not converted: MCC's bitmap pixel storage and \
             geometry streams are not settled (docs/formats/tags/pc-bitmaps.md)",
            tag.key
        )));
    }
    let mut cx = Cx {
        key: tag.key.to_string(),
        raw,
        way,
        bump_palette,
        read: HashMap::new(),
        tree: tree.clone(),
        made: Vec::new(),
        approximated: Vec::new(),
    };
    if tag.key.group == BITM {
        cx.bitmaps()?;
    } else {
        cx.geometry(tag.key.group)?;
    }
    Ok(Resources {
        tag: LooseTag {
            key: tag.key.clone(),
            body: Body::Tree(cx.tree),
        },
        made: cx.made,
        approximated: cx.approximated,
    })
}

/// One tag's conversion under way.
struct Cx<'a, 'p> {
    /// The tag, as errors name it.
    key: String,
    raw: &'a mut dyn FnMut(&RawRes) -> Result<Vec<u8>>,
    way: Way,
    /// The game's bump palette, for P8 bump and P8 images going to the PC.
    bump_palette: Option<&'p [u32; 256]>,
    /// The source bytes of each raw read so far, by index (a raw two
    /// fields name is read once).
    read: HashMap<u32, Vec<u8>>,
    tree: Tree,
    made: Vec<(RawRes, Vec<u8>)>,
    /// [`Resources::approximated`].
    approximated: Vec<String>,
}

impl Cx<'_, '_> {
    fn invalid(&self, what: impl std::fmt::Display) -> Error {
        Error::Invalid(format!("{}: {what}", self.key))
    }

    /// The source bytes of raw `index`, cut to `size` when that is
    /// nonzero and shorter.
    fn source(&mut self, index: u32, size: u32) -> Result<Vec<u8>> {
        if !self.read.contains_key(&index) {
            let r = self
                .tree
                .raws
                .get(index as usize)
                .cloned()
                .ok_or_else(|| self.invalid(format!("raw {index} is not in the tree")))?;
            let bytes = (self.raw)(&r).map_err(|e| {
                let place = match r.origin {
                    Origin::Local => "the map's own file".to_string(),
                    Origin::External { file, offset } => format!("{file:?} at {offset:#x}"),
                };
                self.invalid(format!("raw resource {index} ({place}) cannot be read: {e}"))
            })?;
            self.read.insert(index, bytes);
        }
        let mut bytes = self.read[&index].clone();
        if size != 0 && bytes.len() > size as usize {
            bytes.truncate(size as usize);
        }
        Ok(bytes)
    }

    /// Raw `index` becomes `bytes`, a local resource; the length.
    fn replace(&mut self, index: u32, bytes: Vec<u8>) -> Result<u32> {
        let len = u32::try_from(bytes.len()).map_err(|_| self.invalid("a converted resource exceeds 4 GiB"))?;
        let new = RawRes {
            origin: Origin::Local,
            len,
            hash: sha256(&bytes),
        };
        self.tree.raws[index as usize] = new.clone();
        if !self.made.iter().any(|(r, _)| r.hash == new.hash) {
            self.made.push((new, bytes));
        }
        Ok(len)
    }

    /// Every image of a `bitm`: each LOD through `pc_bitmap`, its length
    /// written, and the element's format, flags and level count from LOD 0.
    /// An image with no LOD 0 resource is left as it is.
    fn bitmaps(&mut self) -> Result<()> {
        let Some(images) = block_at(&self.tree.nodes[0], IMAGES_AT) else {
            return Ok(());
        };
        let node = self
            .tree
            .nodes
            .get(images as usize)
            .ok_or_else(|| self.invalid("the images block names no node"))?;
        if node.count == 0 {
            return Ok(());
        }
        if node.size != IMAGE_SIZE {
            return Err(self.invalid(format!(
                "bitmap images are {:#x}-byte elements, not {IMAGE_SIZE:#x}",
                node.size
            )));
        }
        for i in 0..node.count {
            self.image(images as usize, i)?;
        }
        Ok(())
    }

    fn image(&mut self, images: usize, i: u32) -> Result<()> {
        let base = i * IMAGE_SIZE;
        let node = &self.tree.nodes[images];
        let lods: Vec<(u32, u32)> = (0..3)
            .filter_map(|lod| raw_at(node, base + LOD_AT + 4 * lod).map(|r| (lod, r)))
            .collect();
        if lods.first().is_none_or(|&(lod, _)| lod != 0) {
            return Ok(());
        }
        let e = node.bytes[base as usize..(base + IMAGE_SIZE) as usize].to_vec();
        let shape = Image {
            width: u16_at(&e, WIDTH_AT),
            height: u16_at(&e, HEIGHT_AT),
            depth: e[DEPTH_AT],
            kind: u16_at(&e, KIND_AT).into(),
            format: u16_at(&e, FORMAT_AT).into(),
            mip_count: u16_at(&e, MIP_COUNT_AT),
            flags: u16_at(&e, FLAGS_AT),
            pixels: Vec::new(),
        };
        if self.way == Way::ToPc && self.bump_palette.is_none() {
            let what = match shape.format {
                PixelFormat::P8Bump => Some("P8 bump"),
                PixelFormat::P8 => Some("P8"),
                _ => None,
            };
            if let Some(what) = what {
                return Err(self.invalid(format!(
                    "image {i} is {what}, which needs the game's scene palette to go to the PC: \
                     give the Xbox disc or its default.xbe (h2 cache export --disc)"
                )));
            }
        }
        if self.way == Way::ToPc && matches!(shape.format, PixelFormat::P8) {
            // The tag names no stage; the scene palette is what stages 0..2
            // hold (docs/formats/tags/pc-bitmaps.md, "P8 on Vista").
            self.approximated.push(format!(
                "image {i} is P8 (not bump), widened through the scene palette: the palette bound \
                 at the stage that samples it is not known from the tag"
            ));
        }
        let palette = self.bump_palette;
        let mut first = None;
        for (lod, r) in lods {
            let size_at = LOD_SIZE_AT + 4 * lod as usize;
            let bytes = self.source(r, u32_at(&e, size_at))?;
            let at = |e: tags::Error| format!("image {i} LOD {lod}: {e}");
            let mut sub = lod_shape(&shape, lod).ok_or_else(|| self.invalid(format!("image {i} LOD {lod} is past its levels")))?;
            let (image, out) = match self.way {
                Way::ToPc => {
                    sub.pixels = bytes;
                    let pc = match palette {
                        Some(p) => pc_bitmap::to_pc_with_bump_palette(&sub, p),
                        None => pc_bitmap::to_pc(&sub),
                    }
                    .map_err(|e| self.invalid(at(e)))?;
                    let packed = pc_bitmap::pack_vista(&pc.pixels);
                    (pc, packed)
                }
                Way::ToXbox => {
                    sub.pixels = pc_bitmap::unpack_vista(&bytes).map_err(|e| self.invalid(at(e)))?;
                    let x = pc_bitmap::from_pc(&sub).map_err(|e| self.invalid(at(e)))?;
                    let pixels = x.pixels.clone();
                    (x, pixels)
                }
            };
            let len = self.replace(r, out)?;
            put_u32(&mut self.tree.nodes[images].bytes, base as usize + size_at, len);
            if lod == 0 {
                first = Some(image);
            }
        }
        let image = first.expect("LOD 0 is converted first");
        let b = &mut self.tree.nodes[images].bytes[base as usize..];
        put_u16(b, FORMAT_AT, pc_bitmap::format_id(image.format));
        put_u16(b, FLAGS_AT, image.flags);
        put_u16(b, MIP_COUNT_AT, image.mip_count);
        Ok(())
    }

    /// Every geometry block info of the tree (a raw pointer with a table of
    /// 16-byte resources `+0x10` after it) whose resource is a section
    /// block: through `pc_geometry`, its sizes and table following the new
    /// bytes. `mode` sections give their compression flags; `sbsp` water
    /// definitions' sections also change their indices.
    fn geometry(&mut self, group: FourCC) -> Result<()> {
        let root = &self.tree.nodes[0];
        let sections = if group == MODE { block_at(root, MODE_SECTIONS_AT) } else { None };
        let water = if group == SBSP { block_at(root, WATER_AT) } else { None };
        let mut infos = Vec::new();
        for (n, node) in self.tree.nodes.iter().enumerate() {
            for (o, v) in &node.fields {
                let Value::Raw(r) = *v else { continue };
                let Some(table) = block_at(node, o + RESOURCES_AT) else { continue };
                if self.tree.nodes.get(table as usize).is_some_and(|t| t.size == BlockResource::SIZE as u32) {
                    let owner = if sections == Some(n as u32) {
                        Owner::Model
                    } else if water == Some(n as u32) && node.size != 0 && o % node.size == WATER_BLOCK_INFO_AT {
                        Owner::Water
                    } else {
                        Owner::Other
                    };
                    infos.push((n, *o, r, table as usize, owner));
                }
            }
        }
        for (n, o, r, table, owner) in infos {
            self.block(n, o, r, table, owner)?;
        }
        Ok(())
    }

    fn block(&mut self, n: usize, o: u32, r: u32, table: usize, owner: Owner) -> Result<()> {
        let node = &self.tree.nodes[n];
        let word = |at: u32| u32_at(&node.bytes, (o + at) as usize);
        let (block_size, section_size, resource_size) = (word(BLOCK_SIZE_AT), word(SECTION_SIZE_AT), word(RESOURCE_SIZE_AT));
        let packing = if owner == Owner::Model && node.size as usize > SECTION_FLAGS_AT + 1 {
            let element = (o / node.size * node.size) as usize;
            Packing::from_flags(u16_at(&node.bytes, element + SECTION_FLAGS_AT))
        } else {
            Packing::NONE
        };
        let place = format!("geometry block at node {n} {o:#x}");
        let t = &self.tree.nodes[table];
        let resources = t
            .bytes
            .chunks_exact(BlockResource::SIZE)
            .take(t.count as usize)
            .map(resource)
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| self.invalid(format!("{place}: unknown block resource kind")))?;
        let bytes = self.source(r, block_size)?;
        if !is_section(&bytes) {
            return Ok(());
        }
        let old = EncodedSection {
            block: bytes,
            resources,
            section_size,
            resource_size,
        };
        let new = match (self.way, owner) {
            (Way::ToPc, Owner::Water) => pc_geometry::water_to_pc(&old),
            (Way::ToXbox, Owner::Water) => pc_geometry::water_from_pc(&old),
            (Way::ToPc, _) => pc_geometry::to_pc(&old),
            (Way::ToXbox, _) => pc_geometry::from_pc(&old, packing),
        }
        .map_err(|e| self.invalid(format!("{place}: {e}")))?;
        if new == old {
            return Ok(());
        }
        let count = u32::try_from(new.resources.len()).map_err(|_| self.invalid(format!("{place}: too many resources")))?;
        let len = self.replace(r, new.block)?;
        let b = &mut self.tree.nodes[n].bytes;
        put_u32(b, (o + BLOCK_SIZE_AT) as usize, len);
        put_u32(b, (o + SECTION_SIZE_AT) as usize, new.section_size);
        put_u32(b, (o + RESOURCE_SIZE_AT) as usize, new.resource_size);
        put_u32(b, (o + RESOURCES_AT) as usize, count);
        let t = &mut self.tree.nodes[table];
        t.bytes = new.resources.iter().flat_map(BlockResource::encode).collect();
        t.count = count;
        Ok(())
    }
}

/// The level-`lod` chain's shape: the dimensions halved `lod` times, the
/// levels from `lod` on. `None` past the last level.
fn lod_shape(image: &Image, lod: u32) -> Option<Image> {
    let mip_count = image.mip_count.checked_sub(u16::try_from(lod).ok()?)?;
    let half = |v: u16| (v >> lod).max(1);
    Some(Image {
        width: half(image.width),
        height: half(image.height),
        depth: match image.kind {
            TextureKind::D3 => (image.depth >> lod).max(1),
            _ => image.depth,
        },
        kind: image.kind,
        format: image.format,
        mip_count,
        flags: image.flags,
        pixels: Vec::new(),
    })
}

/// Whether `bytes` start as a geometry block does (`blkh`).
fn is_section(bytes: &[u8]) -> bool {
    bytes.len() >= 12 && FourCC::from_u32(u32_at(bytes, 0)) == FourCC(*b"blkh")
}

/// A 16-byte block resource entry (`tags::geometry::BlockResource`);
/// `None` for an unknown kind.
fn resource(b: &[u8]) -> Option<BlockResource> {
    let kind = match b[0] {
        0 => ResourceKind::Block,
        1 => ResourceKind::Data,
        2 => ResourceKind::VertexBuffer,
        _ => return None,
    };
    let offset = u32_at(b, 0xc);
    Some(BlockResource {
        kind,
        unknown_1: b[1],
        unknown_2: u16_at(b, 2),
        field_offset: u16_at(b, 4),
        secondary: u16_at(b, 6),
        size: u32_at(b, 8),
        offset: (offset != u32::MAX).then_some(offset),
    })
}

/// The child node of the block field at `at`.
fn block_at(node: &Node, at: u32) -> Option<u32> {
    node.fields.iter().find_map(|(o, v)| match v {
        Value::Block(c) if *o == at => Some(*c),
        _ => None,
    })
}

/// The raw index of the raw field at `at`.
fn raw_at(node: &Node, at: u32) -> Option<u32> {
    node.fields.iter().find_map(|(o, v)| match v {
        Value::Raw(r) if *o == at => Some(*r),
        _ => None,
    })
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

fn put_u16(b: &mut [u8], at: usize, v: u16) {
    b[at..at + 2].copy_from_slice(&v.to_le_bytes());
}

fn put_u32(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}
