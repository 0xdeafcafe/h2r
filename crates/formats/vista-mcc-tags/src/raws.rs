//! A tag's raw resources betwee the Xbox and Vista/MCC forms: bitmap pixels
//! (`tags::vista_mcc_bitmap`) and geometry blocks (`tags::vista_mcc_geometry`). The tree
//! conversion of [`crate::convert`] moves fields and leaves resource bytes
//! alone; this is the step after it.
//!
//! See `docs/formats/tags/vista-mcc-layouts.md`, "Converting raw resources".
use map::FourCC;
use vista_mcc_map::VistaMccKind;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use map::TagId;
use tags::geometry::{BlockResource, GeometryBlockInfo, LoadedBlock, ResourceKind};
use tags::geometry_write::EncodedSection;
use tags::vista_mcc_bitmap::{self, Image, PaletteFit};
use tags::vista_mcc_geometry::{self, Packing};
use tags::repo::{Body, Error, LooseTag, Node, Origin, RawRes, Result, TagKey, Tree, Value, sha256};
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
    /// widened through the scene palette (`docs/formats/tags/vista-mcc-bitmaps.md`,
    /// "P8 on Vista").
    pub approximated: Vec<String>,
    /// How each image of a lightmap bitmap went (given
    /// [`LightmapPages`]); empty otherwise.
    pub pages: Vec<LightmapPage>,
}

/// `ltmp +0x80`: the lightmap groups (Xbox and Vista).
const LTMP_GROUPS_AT: u32 = 0x80;
const LTMP_GROUP_SIZE: u32 = 0x68;
/// In a lightmap group: the palettes block, the bitmap reference's datum,
/// and the cluster and instance render infos.
const GROUP_PALETTES_AT: u32 = 0x8;
const GROUP_BITMAP_AT: u32 = 0x1c;
const GROUP_RENDER_INFOS_AT: [u32; 2] = [0x28, 0x48];
/// A palette: 256 `A8R8G8B8` words.
const PALETTE_SIZE: u32 = 0x400;
/// A render info: page `i16` at `+0`, palette `i8` at `+2`.
const RENDER_INFO_SIZE: u32 = 4;

/// One palette a render info names with a page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PagePalette {
    /// The lightmap group (`ltmp +0x80`) whose palettes hold it.
    pub group: u32,
    /// Its index in the group's palettes (`+0x8`).
    pub index: u8,
    /// Its 256 `A8R8G8B8` entries.
    pub colours: Box<[u32; 256]>,
}

/// What the `ltmp` naming one lightmap bitmap pairs its pages with, from
/// the render infos of every group naming the bitmap.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LightmapPages {
    /// By page (image index): each palette named with it, the first named
    /// first; a palette of the same colours named again is not repeated.
    pub palettes: BTreeMap<u16, Vec<PagePalette>>,
    /// Pages named with palette `-1` (a colour page).
    pub colour: BTreeSet<u16>,
}

impl LightmapPages {
    /// `other` (another group or `ltmp` naming the same bitmap) added.
    pub fn merge(&mut self, other: LightmapPages) {
        self.colour.extend(other.colour);
        for (page, palettes) in other.palettes {
            let named = self.palettes.entry(page).or_default();
            for p in palettes {
                if !named.iter().any(|n| n.colours == p.colours) {
                    named.push(p);
                }
            }
        }
    }
}

/// How one image of a lightmap bitmap went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LightmapPage {
    /// The image index.
    pub image: u32,
    /// What became of it.
    pub how: PageHow,
}

/// What became of a lightmap page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PageHow {
    /// Made P8 through palette `index` of lightmap group `group`, each
    /// texel its nearest entry (`fit`, over every LOD); `others` more
    /// palettes (or palette `-1`) are named with the page and not used.
    Palette {
        /// The lightmap group.
        group: u32,
        /// The palette's index in the group.
        index: u8,
        /// How near the texels came to its entries.
        fit: PaletteFit,
        /// Other palettes named with the page, not used.
        others: usize,
    },
    /// Named with palette `-1` only: kept a colour page, as the Xbox reads one.
    Colour,
    /// No render info names it: kept a colour page, which nothing draws.
    Unnamed,
}

impl LightmapPage {
    /// Whether the page is not exactly what Vista holds in the Xbox form:
    /// a texel off its palette, a palette left unused, or not made P8 with
    /// nothing naming it.
    pub fn approximated(&self) -> bool {
        match &self.how {
            PageHow::Palette { fit, others, .. } => !fit.is_exact() || *others > 0,
            PageHow::Colour => false,
            PageHow::Unnamed => true,
        }
    }
}

/// Each lightmap bitmap `ltmp` (Xbox or Vista layout: the same) names,
/// with the palettes its render infos pair each page with.
///
/// # Errors
///
/// A palette index past its group's palettes, or a block of the wrong
/// element size.
pub fn lightmap_pages(ltmp: &LooseTag) -> Result<Vec<(TagKey, LightmapPages)>> {
    let bad = |what: String| Error::Invalid(format!("{}: {what}", ltmp.key));
    let Some(tree) = ltmp.tree() else {
        return Ok(Vec::new());
    };
    if tree.nodes.is_empty() {
        return Ok(Vec::new());
    }
    let child = |node: &Node, at: u32, size: u32| -> Result<Option<usize>> {
        let Some(n) = block_at(node, at) else { return Ok(None) };
        let c = tree.nodes.get(n as usize).ok_or_else(|| bad(format!("block {at:#x} names no node")))?;
        if c.count > 0 && c.size != size {
            return Err(bad(format!("block {at:#x} holds {:#x}-byte elements, not {size:#x}", c.size)));
        }
        Ok(Some(n as usize))
    };
    let mut out: BTreeMap<TagKey, LightmapPages> = BTreeMap::new();
    let Some(groups) = child(&tree.nodes[0], LTMP_GROUPS_AT, LTMP_GROUP_SIZE)?.map(|n| &tree.nodes[n]) else {
        return Ok(Vec::new());
    };
    for g in 0..groups.count {
        let base = g * LTMP_GROUP_SIZE;
        let bitmap = groups.fields.iter().find_map(|(o, v)| match v {
            Value::Ref(k) if *o == base + GROUP_BITMAP_AT => Some(k.clone()),
            _ => None,
        });
        let Some(bitmap) = bitmap else { continue };
        // The group's fields, as a node of one element for `child`.
        let element = Node {
            bytes: Vec::new(),
            count: 1,
            size: LTMP_GROUP_SIZE,
            align: groups.align,
            fields: groups
                .fields
                .iter()
                .filter(|(o, _)| (base..base + LTMP_GROUP_SIZE).contains(o))
                .map(|(o, v)| (o - base, v.clone()))
                .collect(),
        };
        let palettes: Vec<[u32; 256]> = match child(&element, GROUP_PALETTES_AT, PALETTE_SIZE)?.map(|n| &tree.nodes[n]) {
            Some(n) => n
                .bytes
                .chunks_exact(PALETTE_SIZE as usize)
                .take(n.count as usize)
                .map(|p| std::array::from_fn(|i| u32_at(p, 4 * i)))
                .collect(),
            None => Vec::new(),
        };
        let pages = out.entry(bitmap).or_default();
        for at in GROUP_RENDER_INFOS_AT {
            let Some(infos) = child(&element, at, RENDER_INFO_SIZE)?.map(|n| &tree.nodes[n]) else { continue };
            for info in infos.bytes.chunks_exact(RENDER_INFO_SIZE as usize).take(infos.count as usize) {
                let Ok(page) = u16::try_from(u16_at(info, 0) as i16) else { continue };
                let Ok(index) = u8::try_from(info[2] as i8) else {
                    pages.colour.insert(page);
                    continue;
                };
                let colours = palettes.get(usize::from(index)).ok_or_else(|| {
                    bad(format!(
                        "group {g}: a render info names palette {index} of {} for page {page}",
                        palettes.len()
                    ))
                })?;
                let named = pages.palettes.entry(page).or_default();
                if !named.iter().any(|p| *p.colours == *colours) {
                    named.push(PagePalette {
                        group: g,
                        index,
                        colours: Box::new(*colours),
                    });
                }
            }
        }
    }
    Ok(out.into_iter().collect())
}

/// Groups whose resources differ between Xbox and Vista/MCC.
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
/// flags (`vista_mcc_geometry::Packing`).
const MODE_SECTIONS_AT: u32 = 0x24;
const SECTION_FLAGS_AT: usize = 0x1a;
/// The structure BSP group, whose water definitions (`sbsp +0x214`, Xbox
/// and Vista) hold a section with quad indices on the Xbox and triangle
/// indices on Vista (`vista_mcc_geometry::water_to_vista_mcc`).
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

/// Whether `group`'s resources differ between Xbox and Vista/MCC.
pub fn converts(group: FourCC) -> bool {
    CONVERTED.iter().any(|g| group == FourCC(**g))
}

/// `tag`, already in the Xbox layout, with its `kind` resources in the
/// Xbox form. `raw` reads a resource the tree names. A lightmap bitmap
/// stays 32-bit: use [`to_xbox_with_lightmap`].
pub fn to_xbox(
    tag: &LooseTag,
    kind: VistaMccKind,
    raw: &mut dyn FnMut(&RawRes) -> Result<Vec<u8>>,
) -> Result<Resources> {
    convert(tag, kind, raw, Way::ToXbox, None, None)
}

/// [`to_xbox`], with the pages of a lightmap bitmap made P8 through the
/// palettes `lightmap` (from the `ltmp` naming the bitmap,
/// [`lightmap_pages`]) pairs them with (`vista_mcc_bitmap::lightmap_from_vista_mcc`).
/// [`Resources::pages`] says how each image went; `None` is [`to_xbox`].
pub fn to_xbox_with_lightmap(
    tag: &LooseTag,
    kind: VistaMccKind,
    lightmap: Option<&LightmapPages>,
    raw: &mut dyn FnMut(&RawRes) -> Result<Vec<u8>>,
) -> Result<Resources> {
    convert(tag, kind, raw, Way::ToXbox, None, lightmap)
}

/// `tag`, already in the `kind` layout, with its Xbox resources in the
/// `kind` form. `raw` reads a resource the tree names. A P8 bump or P8
/// image is refused: use [`to_vista_mcc_with_bump_palette`], or
/// [`to_vista_mcc_with_palettes`] for a lightmap page.
pub fn to_vista_mcc(
    tag: &LooseTag,
    kind: VistaMccKind,
    raw: &mut dyn FnMut(&RawRes) -> Result<Vec<u8>>,
) -> Result<Resources> {
    convert(tag, kind, raw, Way::ToVistaMcc, None, None)
}

/// [`to_vista_mcc`], with P8 bump and P8 images widened through `bump_palette`,
/// the game's scene palette (`tags::lighting::scene_palette` of the disc's
/// `default.xbe`; `vista_mcc_bitmap::to_vista_mcc_with_bump_palette`). Each P8 image is
/// listed in [`Resources::approximated`]. `None` refuses both as
/// [`to_vista_mcc`] does.
pub fn to_vista_mcc_with_bump_palette(
    tag: &LooseTag,
    kind: VistaMccKind,
    bump_palette: Option<&[u32; 256]>,
    raw: &mut dyn FnMut(&RawRes) -> Result<Vec<u8>>,
) -> Result<Resources> {
    convert(tag, kind, raw, Way::ToVistaMcc, bump_palette, None)
}

/// [`to_vista_mcc_with_bump_palette`], with the P8 pages of a lightmap bitmap
/// widened to `A8R8G8B8` through the one palette `lightmap` pairs each
/// with (`vista_mcc_bitmap::lightmap_to_vista_mcc`), as Vista holds its pages. A P8 page
/// named with no palette, or with two, is refused.
pub fn to_vista_mcc_with_palettes(
    tag: &LooseTag,
    kind: VistaMccKind,
    bump_palette: Option<&[u32; 256]>,
    lightmap: Option<&LightmapPages>,
    raw: &mut dyn FnMut(&RawRes) -> Result<Vec<u8>>,
) -> Result<Resources> {
    convert(tag, kind, raw, Way::ToVistaMcc, bump_palette, lightmap)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    ToVistaMcc,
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
    kind: VistaMccKind,
    raw: &mut dyn FnMut(&RawRes) -> Result<Vec<u8>>,
    way: Way,
    bump_palette: Option<&[u32; 256]>,
    lightmap: Option<&LightmapPages>,
) -> Result<Resources> {
    let unchanged = || Resources {
        tag: tag.clone(),
        made: Vec::new(),
        approximated: Vec::new(),
        pages: Vec::new(),
    };
    let Some(tree) = tag.tree() else {
        return Ok(unchanged());
    };
    if tree.raws.is_empty() || !converts(tag.key.group) {
        return Ok(unchanged());
    }
    if kind == VistaMccKind::Mcc {
        return Err(Error::Invalid(format!(
            "{}: MCC raw resources are not converted: MCC's bitmap pixel storage and \
             geometry streams are not settled (docs/formats/tags/vista-mcc-bitmaps.md)",
            tag.key
        )));
    }
    let mut cx = Cx {
        key: tag.key.to_string(),
        raw,
        way,
        bump_palette,
        lightmap,
        read: HashMap::new(),
        original: tree.raws.clone(),
        tree: tree.clone(),
        made: Vec::new(),
        approximated: Vec::new(),
        pages: Vec::new(),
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
        pages: cx.pages,
    })
}

/// One tag's conversion under way.
struct Cx<'a, 'p> {
    /// The tag, as errors name it.
    key: String,
    raw: &'a mut dyn FnMut(&RawRes) -> Result<Vec<u8>>,
    way: Way,
    /// The game's bump palette, for P8 bump and P8 images going to Vista or MCC.
    bump_palette: Option<&'p [u32; 256]>,
    /// The palettes of a lightmap bitmap's pages.
    lightmap: Option<&'p LightmapPages>,
    /// The source bytes of each raw read so far, by index (a raw two
    /// fields name is read once).
    read: HashMap<u32, Vec<u8>>,
    /// The tree's raws before any was replaced: what `read` holds.
    original: Vec<RawRes>,
    tree: Tree,
    made: Vec<(RawRes, Vec<u8>)>,
    /// [`Resources::approximated`].
    approximated: Vec<String>,
    pages: Vec<LightmapPage>,
}

impl<'p> Cx<'_, 'p> {
    fn invalid(&self, what: impl std::fmt::Display) -> Error {
        Error::Invalid(format!("{}: {what}", self.key))
    }

    /// For image `i` (of `format`) of a lightmap bitmap: the palette it
    /// goes through (`None`: the plain conversion) and, to the Xbox, how
    /// it goes. Not a lightmap bitmap: `(None, None)`. To the Vista/MCC, a P8 page
    /// takes the one palette named with it; none or two are refused.
    fn page_plan(&self, i: u32, format: PixelFormat) -> Result<(Option<&'p PagePalette>, Option<PageHow>)> {
        let Some(lightmap) = self.lightmap else {
            return Ok((None, None));
        };
        let page = u16::try_from(i).ok();
        let named: &'p [PagePalette] = page.and_then(|p| lightmap.palettes.get(&p)).map(Vec::as_slice).unwrap_or(&[]);
        let colour = page.is_some_and(|p| lightmap.colour.contains(&p));
        match self.way {
            Way::ToXbox => Ok(match named.split_first() {
                Some((p, rest)) => (
                    Some(p),
                    Some(PageHow::Palette {
                        group: p.group,
                        index: p.index,
                        fit: PaletteFit::default(),
                        others: rest.len() + usize::from(colour),
                    }),
                ),
                None if colour => (None, Some(PageHow::Colour)),
                None => (None, Some(PageHow::Unnamed)),
            }),
            Way::ToVistaMcc if format != PixelFormat::P8 => Ok((None, None)),
            Way::ToVistaMcc => match (named, colour) {
                ([p], false) => Ok((Some(p), None)),
                ([], false) => Err(self.invalid(format!(
                    "lightmap page {i} is P8 and no render info of its ltmp names a palette for it"
                ))),
                _ => Err(self.invalid(format!(
                    "lightmap page {i} is P8 and its ltmp names it with {} palettes{}; Vista's page is one palette's colours",
                    named.len(),
                    if colour { " and palette -1" } else { "" }
                ))),
            },
        }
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
        let new = self.made_resource(bytes)?;
        let len = new.len;
        self.tree.raws[index as usize] = new;
        Ok(len)
    }

    /// `bytes` as a local resource the conversion made.
    fn made_resource(&mut self, bytes: Vec<u8>) -> Result<RawRes> {
        let len = u32::try_from(bytes.len()).map_err(|_| self.invalid("a converted resource exceeds 4 GiB"))?;
        let new = RawRes {
            origin: Origin::Local,
            len,
            hash: sha256(&bytes),
        };
        if !self.made.iter().any(|(r, _)| r.hash == new.hash) {
            self.made.push((new.clone(), bytes));
        }
        Ok(new)
    }

    /// Every image of a `bitm`: each LOD through `vista_mcc_bitmap`, its length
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
        // A P8 image of a bitmap an `ltmp` names is a lightmap page: it goes
        // through its own palette (`page_plan`), never the scene palette.
        let plain_p8 = shape.format == PixelFormat::P8 && self.lightmap.is_none();
        if self.way == Way::ToVistaMcc && self.bump_palette.is_none() {
            let what = match shape.format {
                PixelFormat::P8Bump => Some("P8 bump"),
                PixelFormat::P8 if plain_p8 => Some("P8"),
                _ => None,
            };
            if let Some(what) = what {
                return Err(self.invalid(format!(
                    "image {i} is {what}, which needs the game's scene palette to go to the Vista/MCC: \
                     give the Xbox disc or its default.xbe (h2 cache export --disc)"
                )));
            }
        }
        if self.way == Way::ToVistaMcc && plain_p8 {
            // The tag names no stage; the scene palette is what stages 0..2
            // hold (docs/formats/tags/vista-mcc-bitmaps.md, "P8 on Vista").
            self.approximated.push(format!(
                "image {i} is P8 (not bump), widened through the scene palette: the palette bound \
                 at the stage that samples it is not known from the tag"
            ));
        }
        let palette = self.bump_palette;
        // A lightmap page: the palette it goes through, and how it went.
        let (through, mut how) = self.page_plan(i, shape.format)?;
        let mut first = None;
        for (lod, r) in lods {
            let size_at = LOD_SIZE_AT + 4 * lod as usize;
            let bytes = self.source(r, u32_at(&e, size_at))?;
            let at = |e: tags::Error| format!("image {i} LOD {lod}: {e}");
            let mut sub = lod_shape(&shape, lod).ok_or_else(|| self.invalid(format!("image {i} LOD {lod} is past its levels")))?;
            let (image, out) = match self.way {
                Way::ToVistaMcc => {
                    sub.pixels = bytes;
                    let pc = match (through, palette) {
                        (Some(p), _) => vista_mcc_bitmap::lightmap_to_vista_mcc(&sub, &p.colours),
                        (None, Some(p)) => vista_mcc_bitmap::to_vista_mcc_with_bump_palette(&sub, p),
                        (None, None) => vista_mcc_bitmap::to_vista_mcc(&sub),
                    }
                    .map_err(|e| self.invalid(at(e)))?;
                    let packed = vista_mcc_bitmap::pack_vista(&pc.pixels);
                    (pc, packed)
                }
                Way::ToXbox => {
                    sub.pixels = vista_mcc_bitmap::unpack_vista(&bytes).map_err(|e| self.invalid(at(e)))?;
                    let x = match through {
                        Some(p) => {
                            let (x, fit) = vista_mcc_bitmap::lightmap_from_vista_mcc(&sub, &p.colours).map_err(|e| self.invalid(at(e)))?;
                            if let Some(PageHow::Palette { fit: sum, .. }) = &mut how {
                                add_fit(sum, fit);
                            }
                            x
                        }
                        None => vista_mcc_bitmap::from_vista_mcc(&sub).map_err(|e| self.invalid(at(e)))?,
                    };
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
        if let Some(how) = how {
            self.pages.push(LightmapPage { image: i, how });
        }
        let image = first.expect("LOD 0 is converted first");
        let b = &mut self.tree.nodes[images].bytes[base as usize..];
        put_u16(b, FORMAT_AT, vista_mcc_bitmap::format_id(image.format));
        put_u16(b, FLAGS_AT, image.flags);
        put_u16(b, MIP_COUNT_AT, image.mip_count);
        Ok(())
    }

    /// Every geometry block info of the tree (a raw pointer with a table of
    /// 16-byte resources `+0x10` after it) whose resource is a section
    /// block: through `vista_mcc_geometry`, its sizes and table following the new
    /// bytes. `mode` sections give their compression flags; `sbsp` water
    /// definitions' sections also change their indices.
    ///
    /// A tree read from a cache file names one table node (and one raw)
    /// from every info whose table (or block) has the same bytes. So every
    /// table and block is read before any is written, an info whose new
    /// table or block differs from what its node or raw already took gets
    /// a node or raw of its own, and every info is parsed back at the end.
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
        let mut done = Vec::with_capacity(infos.len());
        for (n, o, r, table, owner) in infos {
            if let Some(d) = self.block(n, o, r, table, owner)? {
                done.push(d);
            }
        }
        // What each table node and raw already holds: the table bytes, and
        // the new block's hash (`None`: the bytes as read).
        let mut tables: HashMap<usize, Vec<u8>> = HashMap::new();
        let mut raws: HashMap<u32, Option<[u8; 32]>> = HashMap::new();
        for d in &done {
            let table: Vec<u8> = d.new.resources.iter().flat_map(BlockResource::encode).collect();
            let count = u32::try_from(d.new.resources.len()).map_err(|_| self.invalid(format!("{}: too many resources", d.place())))?;
            match tables.get(&d.table) {
                None => {
                    let t = &mut self.tree.nodes[d.table];
                    t.bytes = table.clone();
                    t.count = count;
                    tables.insert(d.table, table);
                }
                Some(held) if *held == table => {}
                Some(_) => {
                    let mut own = self.tree.nodes[d.table].clone();
                    own.bytes = table;
                    own.count = count;
                    let at = u32::try_from(self.tree.nodes.len()).map_err(|_| self.invalid("too many nodes"))?;
                    self.tree.nodes.push(own);
                    repoint(&mut self.tree.nodes[d.n], d.o + RESOURCES_AT, Value::Block(at));
                }
            }
            let want = d.changed.then(|| sha256(&d.new.block));
            match raws.get(&d.raw) {
                None => {
                    if d.changed {
                        self.replace(d.raw, d.new.block.clone())?;
                    }
                    raws.insert(d.raw, want);
                }
                Some(held) if *held == want => {}
                Some(_) => {
                    let res = if d.changed { self.made_resource(d.new.block.clone())? } else { self.original[d.raw as usize].clone() };
                    let at = u32::try_from(self.tree.raws.len()).map_err(|_| self.invalid("too many raws"))?;
                    self.tree.raws.push(res);
                    repoint(&mut self.tree.nodes[d.n], d.o, Value::Raw(at));
                }
            }
            if d.changed {
                let len = d.new.block.len() as u32;
                let b = &mut self.tree.nodes[d.n].bytes;
                put_u32(b, (d.o + BLOCK_SIZE_AT) as usize, len);
                put_u32(b, (d.o + SECTION_SIZE_AT) as usize, d.new.section_size);
                put_u32(b, (d.o + RESOURCE_SIZE_AT) as usize, d.new.resource_size);
                put_u32(b, (d.o + RESOURCES_AT) as usize, count);
            }
        }
        for d in &done {
            self.reads_back(d.n, d.o).map_err(|e| self.invalid(format!("{}: does not read back: {e}", d.place())))?;
        }
        Ok(())
    }

    /// The section block info at `o` of node `n`, as the tree now holds it,
    /// parsed with `LoadedBlock::parse` against the bytes its raw names.
    fn reads_back(&self, n: usize, o: u32) -> std::result::Result<(), String> {
        let node = &self.tree.nodes[n];
        let word = |at: u32| u32_at(&node.bytes, (o + at) as usize);
        let r = raw_at(node, o).ok_or("its raw field is gone")?;
        let table = block_at(node, o + RESOURCES_AT).ok_or("its resource table is gone")?;
        let t = self.tree.nodes.get(table as usize).ok_or("its resource table names no node")?;
        let resources = t
            .bytes
            .chunks_exact(BlockResource::SIZE)
            .take(t.count as usize)
            .map(resource)
            .collect::<Option<Vec<_>>>()
            .ok_or("unknown block resource kind")?;
        let hash = self.tree.raws.get(r as usize).ok_or("its raw is not in the tree")?.hash;
        let mut bytes = self
            .made
            .iter()
            .find(|(m, _)| m.hash == hash)
            .map(|(_, b)| b)
            .or_else(|| {
                self.original
                    .iter()
                    .enumerate()
                    .filter(|(_, x)| x.hash == hash)
                    .find_map(|(i, _)| self.read.get(&(i as u32)))
            })
            .ok_or("its bytes were neither read nor made")?
            .clone();
        let block_size = word(BLOCK_SIZE_AT);
        bytes.truncate(block_size as usize);
        let info = GeometryBlockInfo {
            block: None,
            block_size,
            section_size: word(SECTION_SIZE_AT),
            resource_size: word(RESOURCE_SIZE_AT),
            resources,
            owner: TagId::NULL,
            runtime_block_offset: 0,
            runtime_loaded: 0,
            unknown_1f: 0,
            runtime_cache_handle: u32::MAX,
        };
        LoadedBlock::parse(&info, bytes).map(drop).map_err(|e| e.to_string())
    }

    /// The section block of the info at `o` of node `n` (raw `r`, resource
    /// table node `table`) through `vista_mcc_geometry`, nothing written. `None`
    /// when the raw is not a section block.
    fn block(&mut self, n: usize, o: u32, r: u32, table: usize, owner: Owner) -> Result<Option<Converted>> {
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
            return Ok(None);
        }
        let old = EncodedSection {
            block: bytes,
            resources,
            section_size,
            resource_size,
        };
        let new = match (self.way, owner) {
            (Way::ToVistaMcc, Owner::Water) => vista_mcc_geometry::water_to_vista_mcc(&old),
            (Way::ToXbox, Owner::Water) => vista_mcc_geometry::water_from_vista_mcc(&old),
            (Way::ToVistaMcc, _) => vista_mcc_geometry::to_vista_mcc(&old),
            (Way::ToXbox, _) => vista_mcc_geometry::from_vista_mcc(&old, packing),
        }
        .map_err(|e| self.invalid(format!("{place}: {e}")))?;
        Ok(Some(Converted {
            n,
            o,
            raw: r,
            table,
            changed: new != old,
            new,
        }))
    }
}

/// One geometry block info's section, converted and not yet written.
struct Converted {
    /// The node and offset of the info.
    n: usize,
    o: u32,
    /// The raw and the resource table node the info names, as read.
    raw: u32,
    table: usize,
    /// The new section (the old one when `changed` is false).
    new: EncodedSection,
    changed: bool,
}

impl Converted {
    fn place(&self) -> String {
        format!("geometry block at node {} {:#x}", self.n, self.o)
    }
}

/// The field at `at` of `node` now names `value`.
fn repoint(node: &mut Node, at: u32, value: Value) {
    if let Some((_, v)) = node.fields.iter_mut().find(|(o, _)| *o == at) {
        *v = value;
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

/// `fit` added to `sum`: one LOD's texels to the image's.
fn add_fit(sum: &mut PaletteFit, fit: PaletteFit) {
    sum.texels += fit.texels;
    sum.exact += fit.exact;
    sum.translucent += fit.translucent;
    sum.max_error = sum.max_error.max(fit.max_error);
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
