//! Stage images for the translated passes: each material stage's bitmap
//! decoded as its stage samples it, a palettized one (P8, P8 bump)
//! expanded through the palette bound at its stage, once per palette
//! ([`StageDecoder`]). The game's glue gives it the device's palettes;
//! the editor gives it none, so a palettized stage bitmap is refused
//! there with its cause.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use map::{Map, TagId};

use crate::gpu::Image;

/// The device palette at each texture stage (`A8R8G8B8` entries), or
/// `None`: what a palettized stage bitmap (P8, P8 bump) is sampled through
/// on the D3D path. A world keeps those of the stages it expanded
/// bitmaps through.
pub type StagePalettes = [Option<Vec<u32>>; 4];

/// Stage images by (bitmap, image index).
pub type StageImages = HashMap<(TagId, u32), Image>;

/// Lets go of the decoded stage images a load cached, once what it built
/// from them is uploaded: a texture on the GPU is the only copy that
/// stays (unified memory makes a CPU copy kept after upload pure waste).
/// The decoder's records stay valid: an image asked for again is decoded
/// again ([`StageDecoder::take`]).
pub fn release_decoded(images: &mut StageImages, layered: &mut LayeredImages) {
    *images = StageImages::new();
    *layered = LayeredImages::new();
}

/// Stage images that are not 2D (cubes, volumes), by (bitmap, image
/// index): what [`layered_dimension`] decodes.
pub type LayeredImages = HashMap<(TagId, u32), crate::light_gpu::LayeredImage>;

/// The shape of image `index` of `bitmap` as a stage samples it, a cube or
/// a volume decoded whole into `images` (2D images are left to the stage
/// decoder, [`StageDecoder`]). Keep cube faces and volume slices together:
/// passing face zero to the two-dimensional image decoder changes both
/// the fetch and its coordinates. A palettized or linear layered bitmap is
/// refused, named.
pub fn layered_dimension<R: std::io::Read + std::io::Seek>(
    map: &mut Map<R>, files: &mut assets::ResourceFiles, bitmap: TagId, index: u32,
    images: &mut LayeredImages,
) -> Result<crate::light_gpu::TextureDim, String> {
    layered_dimension_in(None, map, files, bitmap, index, images)
}

/// [`layered_dimension`], its decode made once across the threads sharing
/// `shared` (`None`: decoded here).
pub fn layered_dimension_in<R: std::io::Read + std::io::Seek>(
    shared: Option<&SharedDecodes>, map: &mut Map<R>, files: &mut assets::ResourceFiles, bitmap: TagId, index: u32,
    images: &mut LayeredImages,
) -> Result<crate::light_gpu::TextureDim, String> {
    let tags::TagData::Bitmap(tag) = tags::DecodedTag::read(map, bitmap).map_err(|e| e.to_string())?.data else {
        return Err("stage datum is not a bitmap".into());
    };
    let image = tag.images.get(index as usize).ok_or("bitmap has no such image")?;
    let dim = match image.kind {
        tags::TextureKind::D2 => return Ok(crate::light_gpu::TextureDim::D2),
        tags::TextureKind::D3 => crate::light_gpu::TextureDim::D3,
        tags::TextureKind::Cube => crate::light_gpu::TextureDim::Cube,
        tags::TextureKind::Unknown(kind) => return Err(format!("unknown bitmap shape {kind}")),
    };
    if matches!(image.format, tags::PixelFormat::P8 | tags::PixelFormat::P8Bump) {
        return Err("layered bitmap requires a stage palette".into());
    }
    let mut decode = || -> LayeredDecode {
        let decoded = assets::bitmap::decode_image(image, files).map_err(|e| e.to_string())?;
        if decoded.desc.format.layout() == gfx::format::Layout::Linear {
            return Err("layered bitmap uses linear addressing".into());
        }
        crate::light_gpu::layered(decoded.levels, dim).ok_or_else(|| "incomplete layered bitmap".to_owned())
    };
    let pixels = match shared {
        Some(shared) => (*shared.layered.get_or_decode((bitmap, index), decode).0).clone(),
        None => decode(),
    }?;
    images.insert((bitmap, index), pixels);
    Ok(dim)
}

/// A decode the loads' threads make once between them: the table's slot
/// for a key is claimed by the first thread that asks, which decodes it
/// with no table lock held; the others take the same `Arc` once it is made.
pub struct OnceTable<K, V> {
    slots: Mutex<HashMap<K, Arc<OnceLock<Arc<V>>>>>,
}

impl<K, V> Default for OnceTable<K, V> {
    fn default() -> Self {
        Self { slots: Mutex::new(HashMap::new()) }
    }
}

/// How a [`OnceTable::get_or_decode`] ask was answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Claim {
    /// This asker decoded it.
    Decoded,
    /// Another asker had decoded it.
    Shared,
    /// Another asker was decoding it: this one waited for the result.
    Waited,
}

static DECODED: AtomicU64 = AtomicU64::new(0);
static SHARED: AtomicU64 = AtomicU64::new(0);
static WAITED: AtomicU64 = AtomicU64::new(0);

/// The counters, named as `render.scene` lists them: images and layered
/// bitmaps the object load's threads decoded, those they took from another
/// thread's decode instead of decoding again, and, of those, the asks that
/// waited for a decode still running. A bitmap decoded twice by the load
/// would show as more decodes than the load has distinct images.
pub fn shared_counters() -> impl Iterator<Item = (&'static str, u64)> {
    [
        ("native_stage_image_decoded", DECODED.load(Ordering::Relaxed)),
        ("native_stage_image_shared", SHARED.load(Ordering::Relaxed)),
        ("native_stage_image_waited", WAITED.load(Ordering::Relaxed)),
    ]
    .into_iter()
}

impl<K: std::hash::Hash + Eq, V> OnceTable<K, V> {
    /// The value for `key`, from `decode` when this is the first ask. The
    /// table's lock is held only to find or add the slot, never across
    /// `decode`; a second asker of a key being decoded blocks on that slot
    /// alone.
    pub fn get_or_decode(&self, key: K, decode: impl FnOnce() -> V) -> (Arc<V>, Claim) {
        let slot = {
            let mut slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
            Arc::clone(slots.entry(key).or_default())
        };
        let pending = slot.get().is_none();
        let mut ran = false;
        let value = slot.get_or_init(|| {
            ran = true;
            Arc::new(decode())
        });
        let claim = match (ran, pending) {
            (true, _) => Claim::Decoded,
            (false, true) => Claim::Waited,
            (false, false) => Claim::Shared,
        };
        match claim {
            Claim::Decoded => DECODED.fetch_add(1, Ordering::Relaxed),
            Claim::Shared => SHARED.fetch_add(1, Ordering::Relaxed),
            Claim::Waited => {
                WAITED.fetch_add(1, Ordering::Relaxed);
                SHARED.fetch_add(1, Ordering::Relaxed)
            }
        };
        (Arc::clone(value), claim)
    }

    /// Forgets every slot (askers holding one keep theirs).
    pub fn clear(&self) {
        self.slots.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
}

type StageDecode = Result<(Image, bool, gfx::format::Layout), StageRefusal>;
type LayeredDecode = Result<crate::light_gpu::LayeredImage, String>;

/// What the readers of one object load decode once between them: a 2D
/// stage image by (bitmap, image) and, for a palettized one, the first
/// stage holding its palette; a cube or volume by (bitmap, image). Each
/// reader's [`StageDecoder`] still keeps its own records and image map;
/// only the decode behind them is shared.
#[derive(Default)]
pub struct SharedDecodes {
    stage: OnceTable<(TagId, u32, Option<usize>), StageDecode>,
    layered: OnceTable<(TagId, u32), LayeredDecode>,
}

impl SharedDecodes {
    /// Forgets every decode (the images were uploaded).
    pub fn clear(&self) {
        self.stage.clear();
        self.layered.clear();
    }

    /// [`decode_stage`], made once per (bitmap, image, palette) across the
    /// askers. `canonical`: the first stage holding `stage`'s palette.
    fn stage<R: std::io::Read + std::io::Seek>(
        &self, map: &mut Map<R>, files: &mut assets::ResourceFiles, id: TagId, index: usize, stage: usize,
        palette: &Option<Vec<u32>>, canonical: usize,
    ) -> StageDecode {
        let palettized = match tags::DecodedTag::read(map, id).map(|tag| tag.data) {
            Ok(tags::TagData::Bitmap(b)) => b.images.get(index)
                .is_some_and(|i| matches!(i.format, tags::PixelFormat::P8 | tags::PixelFormat::P8Bump)),
            // Not readable here: the plain decode names why.
            _ => return decode_stage(map, files, id, index, stage, palette),
        };
        let key = (id, index as u32, palettized.then_some(canonical));
        let (made, _) = self.stage.get_or_decode(key, || decode_stage(map, files, id, index, stage, palette));
        (*made).clone()
    }
}



/// Where an object program's stage images come from
/// (`object_program_gpu::lit_model`): each bitmap stage's shape, and its
/// image as that stage samples it, 2D or whole (a cube or a volume, as
/// [`layered_dimension`] decodes it). A closure over 2D images alone is
/// a source for which every bitmap is 2D.
pub trait StageSource {
    /// Image `image` of `bitmap` as stage `stage` samples it, 2D.
    fn image(&mut self, stage: usize, bitmap: TagId, image: u32) -> Option<Image>;

    /// The shape image `image` of `bitmap` is sampled as.
    fn dimension(&mut self, _bitmap: TagId, _image: u32) -> Result<crate::light_gpu::TextureDim, String> {
        Ok(crate::light_gpu::TextureDim::D2)
    }

    /// The cube or volume [`Self::dimension`] decoded for image `image` of
    /// `bitmap`.
    fn layered(&mut self, _bitmap: TagId, _image: u32) -> Option<crate::light_gpu::LayeredImage> {
        None
    }

    /// Why the last image asked for ([`Self::image`] or [`Self::layered`])
    /// did not come, when the source knows: the log's reason for a stage
    /// that does not decode.
    fn refusal(&mut self, _bitmap: TagId, _image: u32) -> Option<String> {
        None
    }
}

impl<F: FnMut(usize, TagId, u32) -> Option<Image>> StageSource for F {
    fn image(&mut self, stage: usize, bitmap: TagId, image: u32) -> Option<Image> {
        self(stage, bitmap, image)
    }
}

/// A [`StageSource`] reading a map: 2D images through the stage decoder
/// into `images`, cubes and volumes whole into `layered`
/// ([`layered_dimension`]), as the structure layers load theirs.
pub struct MapStageSource<'a, R> {
    pub map: &'a mut Map<R>,
    pub files: &'a mut assets::ResourceFiles,
    pub decoder: &'a mut StageDecoder,
    pub images: &'a mut StageImages,
    pub layered: &'a mut LayeredImages,
}

impl<R: std::io::Read + std::io::Seek> StageSource for MapStageSource<'_, R> {
    fn image(&mut self, stage: usize, bitmap: TagId, image: u32) -> Option<Image> {
        self.decoder.decode(&mut *self.map, &mut *self.files, &mut *self.images, bitmap, image, stage, true).ok()?;
        self.images.get(&self.decoder.stage_key((bitmap, image), stage)).cloned()
    }

    fn dimension(&mut self, bitmap: TagId, image: u32) -> Result<crate::light_gpu::TextureDim, String> {
        if let Some(l) = self.layered.get(&(bitmap, image)) {
            return Ok(l.dim);
        }
        let key = (bitmap, image);
        if self.decoder.flat.contains(&key) {
            return Ok(crate::light_gpu::TextureDim::D2);
        }
        let dim = layered_dimension_in(self.decoder.shared().map(|s| &**s), &mut *self.map, &mut *self.files, bitmap, image, &mut *self.layered)?;
        if dim == crate::light_gpu::TextureDim::D2 {
            self.decoder.flat.insert(key);
        }
        Ok(dim)
    }

    /// The cube or volume, decoded here when this load has not asked for
    /// its shape yet: a pass compiled from the memo names its stage's shape
    /// without [`Self::dimension`] being asked again.
    fn layered(&mut self, bitmap: TagId, image: u32) -> Option<crate::light_gpu::LayeredImage> {
        if !self.layered.contains_key(&(bitmap, image)) {
            let _ = layered_dimension_in(self.decoder.shared().map(|s| &**s), &mut *self.map, &mut *self.files, bitmap, image, &mut *self.layered);
        }
        self.layered.get(&(bitmap, image)).cloned()
    }

    fn refusal(&mut self, bitmap: TagId, image: u32) -> Option<String> {
        if let Some(why) = self.decoder.last_refusal() {
            return Some(why.to_owned());
        }
        layered_dimension_in(self.decoder.shared().map(|s| &**s), &mut *self.map, &mut *self.files, bitmap, image, &mut *self.layered).err()
    }
}

/// Stage images as their stages sample them, for every native pass that
/// loads with the world (its layer 3, the transparents; the objects can
/// take it too): a palettized bitmap (P8, P8 bump) is expanded through the
/// device palette bound at its stage when the load started
/// ([`stage_image`]), once per palette it is sampled through; a stage shares
/// an expansion only when it holds the same palette. Records which palettes
/// it used (the host checks they stay bound) and which images do not
/// decode.
#[derive(Default)]
pub struct StageDecoder {
    /// The palettes bound at each stage when the load started.
    palettes: StagePalettes,
    /// Those an expansion used.
    used: StagePalettes,
    /// Each palettized image's expansions: the image index each is cached
    /// under and the stage whose palette made it. The first is under the
    /// image's own index, one per further palette under
    /// [`palette_variant`].
    expanded: HashMap<(TagId, u32), Vec<(u32, usize)>>,
    /// Confirmed 2D shapes for this map. Only cubes and volumes leave
    /// an entry in the layered image map. Palette choice is independent.
    flat: HashSet<(TagId, u32)>,
    /// Images that do not decode at any stage.
    failed: HashMap<(TagId, u32), String>,
    /// Cached images whose D3D coordinates are in texels.
    linear: HashSet<(TagId, u32)>,
    /// Why the last [`Self::decode`] gave no image, `None` after one that
    /// did.
    last: Option<String>,
    /// Decodes made once across the readers of one load
    /// ([`SharedDecodes`]); `None`: this decoder decodes alone.
    shared: Option<Arc<SharedDecodes>>,
}

/// The image index a palettized image's expansion through the palette at
/// `stage` is cached under, when another stage's palette made the first.
/// Real image indices are far below the stage bits.
pub fn palette_variant(image: u32, stage: usize) -> u32 {
    image | ((stage as u32 + 1) << 28)
}

/// Image `image` of `bitmap` decoded again as each of `stages` samples it
/// through `palettes` (a fresh decode per stage, nothing cached), by
/// stage: a live edit's pixels for `GpuWorld::rewrite_image` and
/// `LitObjects::rewrite_image` (docs/apps/studio/realtime-edits.md, "The native
/// refresh"). A stage whose decode fails is absent, which the rewrite
/// refuses.
pub fn decode_stages<R: std::io::Read + std::io::Seek>(
    map: &mut Map<R>,
    files: &mut assets::ResourceFiles,
    palettes: &StagePalettes,
    bitmap: TagId,
    image: u32,
    stages: &[usize],
) -> HashMap<usize, Image> {
    let mut out = HashMap::new();
    for &stage in stages {
        let mut decoder = StageDecoder::new(palettes.clone());
        let mut images = StageImages::new();
        if decoder.decode(map, files, &mut images, bitmap, image, stage, true).is_ok()
            && let Some(decoded) = images.remove(&(bitmap, image))
        {
            out.insert(stage, decoded);
        }
    }
    out
}

impl StageDecoder {
    /// The palettes bound at each stage when the load started.
    pub fn palettes(&self) -> &StagePalettes {
        &self.palettes
    }

    pub fn new(palettes: StagePalettes) -> Self {
        Self {
            palettes,
            ..Self::default()
        }
    }

    /// Decodes through `shared`, so a bitmap another decoder sharing it
    /// decoded is not decoded again.
    pub fn share(&mut self, shared: Arc<SharedDecodes>) {
        self.shared = Some(shared);
    }

    /// The decodes this one shares with others, if it does.
    pub fn shared(&self) -> Option<&Arc<SharedDecodes>> {
        self.shared.as_ref()
    }

    /// Why the last [`Self::decode`] gave no image.
    pub fn last_refusal(&self) -> Option<&str> {
        self.last.as_deref()
    }

    /// The palettes the expansions used, at their stages (the rest
    /// `None`).
    pub fn used(&self) -> &StagePalettes {
        &self.used
    }

    /// Image `image` of `bitmap` as stage `stage` samples it, put in
    /// `images` unless there already: `true` when it is palettized (and
    /// so went through the stage's palette), or why the stage cannot have
    /// it, as `stage <n> bitmap <why>`. `refuse_linear`: a linear texture
    /// is refused (it is not cached as failed: another pass may take it).
    pub fn decode<R: std::io::Read + std::io::Seek>(
        &mut self,
        map: &mut Map<R>,
        files: &mut assets::ResourceFiles,
        images: &mut StageImages,
        bitmap: TagId,
        image: u32,
        stage: usize,
        refuse_linear: bool,
    ) -> Result<bool, String> {
        let key = (bitmap, image);
        if refuse_linear && self.linear.contains(&key) {
            return Err(format!("stage {stage} bitmap is a linear texture"));
        }
        let mut linear = false;
        let shared = self.shared.clone();
        let canonical = self.palettes.get(stage).and_then(|p| self.palettes.iter().position(|q| q == p)).unwrap_or(stage);
        let decoded = self.take(images, key, stage, &mut |palette| {
            let (image, expanded, layout) = match &shared {
                Some(shared) => shared.stage(map, files, bitmap, image as usize, stage, palette, canonical)?,
                None => decode_stage(map, files, bitmap, image as usize, stage, palette)?,
            };
            linear = layout == gfx::format::Layout::Linear;
            if refuse_linear && linear {
                return Err(StageRefusal::Here("is a linear texture"));
            }
            Ok((image, expanded))
        });
        if linear && decoded.is_ok() {
            self.linear.insert(key);
        }
        self.last = decoded.clone().err();
        decoded
    }

    /// The key `key`'s image is cached under as `stage` samples it: its
    /// own, or the expansion through `stage`'s palette when it is
    /// palettized and another stage's palette made the first. A program
    /// stage naming a decoded image takes this index as its `image`.
    pub fn stage_key(&self, key: (TagId, u32), stage: usize) -> (TagId, u32) {
        let (Some(variants), Some(palette)) = (self.expanded.get(&key), self.palettes.get(stage)) else {
            return key;
        };
        variants
            .iter()
            .find(|&&(_, at)| self.palettes[at] == *palette)
            .map_or(key, |&(index, _)| (key.0, index))
    }

    /// [`decode`](Self::decode) with the decode itself as `decode` (given
    /// the stage's palette).
    pub fn take(
        &mut self,
        images: &mut StageImages,
        key: (TagId, u32),
        stage: usize,
        decode: &mut dyn FnMut(&Option<Vec<u32>>) -> Result<(Image, bool), StageRefusal>,
    ) -> Result<bool, String> {
        let palette = self
            .palettes
            .get(stage)
            .ok_or_else(|| format!("stage {stage} does not exist"))?;
        // One expansion per palette: a stage holding the palette an
        // expansion went through shares it. The decoder outlives one
        // `images`: an expansion made into another caller's map (the sun
        // cascades' cutouts, `crate::cutouts::world_cutouts`, read before
        // the world's programs on a host with no game) is made again into
        // this one, under the same index, so `stage_key` names an image
        // this map holds.
        let mut cached = key;
        let mut recorded = false;
        if let Some(variants) = self.expanded.get(&key) {
            if let Some(&(index, _)) = variants.iter().find(|&&(_, at)| self.palettes[at] == *palette) {
                if images.contains_key(&(key.0, index)) {
                    self.used[stage].clone_from(palette);
                    return Ok(true);
                }
                cached = (key.0, index);
                recorded = true;
            } else {
                // Palettized, and none went through this stage's palette:
                // one more, under its own index.
                cached = (key.0, palette_variant(key.1, stage));
            }
        } else if images.contains_key(&key) {
            return Ok(false);
        }
        if let Some(why) = self.failed.get(&key) {
            return Err(format!("stage {stage} bitmap {why}"));
        }
        match decode(palette) {
            Ok((i, expanded)) => {
                images.insert(cached, i);
                if expanded {
                    if !recorded {
                        self.expanded.entry(key).or_default().push((cached.1, stage));
                    }
                    self.used[stage].clone_from(palette);
                }
                Ok(expanded)
            }
            Err(StageRefusal::Image(why)) => {
                let message = format!("stage {stage} bitmap {why}");
                self.failed.insert(key, why);
                Err(message)
            }
            // Not the image's fault: it may do at another stage or pass.
            Err(StageRefusal::Here(why)) => Err(format!("stage {stage} bitmap {why}")),
        }
    }
}

/// Why a stage cannot have a bitmap's image: the image itself, or only
/// here (this stage's palette, or a linear texture this pass refuses).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StageRefusal {
    Image(String),
    Here(&'static str),
}

/// Image `index` of a stage's bitmap at stage `stage`, and whether it was
/// expanded through the stage's palette; or why the stage cannot have it:
/// it does not decode, or it is palettized and the stage has no palette
/// for it ([`stage_image`]). The caller uses the layout to refuse linear
/// textures where the native path cannot use the D3D texel coordinates.
fn decode_stage<R: std::io::Read + std::io::Seek>(
    map: &mut Map<R>,
    files: &mut assets::ResourceFiles,
    id: TagId,
    index: usize,
    stage: usize,
    palette: &Option<Vec<u32>>,
) -> Result<(Image, bool, gfx::format::Layout), StageRefusal> {
    let tags::TagData::Bitmap(b) = tags::DecodedTag::read(map, id)
        .map_err(|_| StageRefusal::Image("does not read".into()))?
        .data
    else {
        return Err(StageRefusal::Image("is not a bitmap".into()));
    };
    let image = b
        .images
        .get(index)
        .ok_or_else(|| StageRefusal::Image("has no such image".into()))?;
    let (d, blocks) = assets::decode_image_blocks(image, files)
        .map_err(|e| StageRefusal::Image(format!("does not decode ({e})")))?;
    let layout = d.desc.format.layout();
    let (image, palettized) = stage_image(image.format, d.levels, stage, palette)?;
    Ok((with_blocks(image, blocks), palettized, layout))
}

/// `image` with its BC blocks, when the D3D path uploads the bitmap as BC
/// (`assets::decode_image_blocks`): the native pass then samples the same
/// GPU-decoded texels. The CPU decoder (`gfx::dxt`) truncates the
/// interpolated colours, the GPU rounds them, which left native lit
/// surfaces one level darker than the D3D path's on a few percent of
/// pixels.
pub fn with_blocks(image: Image, blocks: Option<assets::BlockLevels>) -> Image {
    let Some(b) = blocks else { return image };
    let mut levels: Vec<_> = b
        .levels
        .into_iter()
        .filter(|l| l.face == 0 && l.depth <= 1)
        .collect();
    levels.sort_by_key(|l| l.level);
    image.with_blocks(
        b.host.to_wgpu(),
        levels.into_iter().map(|l| l.rgba).collect(),
    )
}

/// A stage bitmap's decoded levels as the stage samples them, and whether
/// they went through its palette. A palettized format (P8, P8 bump)
/// decodes as its index in every channel, and the D3D path samples it
/// through the device palette bound at its stage: so it is expanded
/// through `palette` (stage 3's is the lightmap's, bound by the structure
/// draw at `0x00015c90`), and refused without a full palette. For the world's layer 3, stages 0..2 hold the device's default
/// palette (bound on every stage at `0x00015b70`; only the lightmap binder
/// binds another, at stage 3).
pub fn stage_image(
    format: tags::PixelFormat,
    levels: Vec<assets::Level>,
    _stage: usize,
    palette: &Option<Vec<u32>>,
) -> Result<(Image, bool), StageRefusal> {
    let palette: Option<[u32; 256]> =
        if matches!(format, tags::PixelFormat::P8 | tags::PixelFormat::P8Bump) {
            let p = palette.as_ref().ok_or(StageRefusal::Here(
                "is palettized and no palette is bound at its stage",
            ))?;
            Some(p.as_slice().try_into().map_err(|_| {
                StageRefusal::Here(
                    "is palettized and its stage's palette has fewer than 256 entries",
                )
            })?)
        } else {
            None
        };
    let mut levels: Vec<_> = levels
        .into_iter()
        .filter(|l| l.face == 0 && l.depth <= 1)
        .collect();
    levels.sort_by_key(|l| l.level);
    let image = Image::from_levels(
        levels
            .into_iter()
            .map(|l| match &palette {
                // Decoded as L8: the index in every channel.
                Some(p) => {
                    let indices: Vec<u8> = l.rgba.chunks_exact(4).map(|t| t[0]).collect();
                    (l.width, l.height, crate::load::expand_page(&indices, p))
                }
                None => (l.width, l.height, l.rgba),
            })
            .collect(),
    )
    .ok_or_else(|| StageRefusal::Image("does not decode".into()))?;
    Ok((image, palette.is_some()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 2x2 level and its 1x1 mip as `assets` decodes a P8 image: the
    /// index in every channel.
    fn indexed(indices: [u8; 4]) -> Vec<assets::Level> {
        let level = |level, width, idx: &[u8]| assets::Level {
            face: 0,
            level,
            width,
            height: width,
            depth: 1,
            rgba: idx.iter().flat_map(|&i| [i, i, i, 0xff]).collect(),
        };
        vec![level(1, 1, &indices[..1]), level(0, 2, &indices)]
    }

    /// A palette of tangent-space normals packed as colours, `A8R8G8B8`.
    fn normals() -> Vec<u32> {
        (0..256u32)
            .map(|i| 0xff00_0000 | ((i ^ 0x80) << 16) | ((0xff - i) << 8) | 0xfe)
            .collect()
    }

    #[test]
    fn a_palettized_bump_map_samples_its_stage_palette_not_its_index() {
        // The 03a A/B: a P8 bump map sampled as its index (grey) gave the
        // bump term a wrong normal, so `r0` clamped to black on most walls
        // and over-brightened others. The stage samples the palette entry,
        // as the D3D path does through the palette bound at that stage.
        let (image, expanded) = stage_image(
            tags::PixelFormat::P8Bump,
            indexed([0, 1, 0x80, 0xff]),
            2,
            &Some(normals()),
        )
        .unwrap();
        assert!(expanded);
        assert_eq!((image.width, image.height), (2, 2));
        let texel = |i: usize| <[u8; 4]>::try_from(&image.rgba[4 * i..4 * i + 4]).unwrap();
        assert_eq!(texel(0), [0x80, 0xff, 0xfe, 0xff]);
        assert_eq!(texel(1), [0x81, 0xfe, 0xfe, 0xff]);
        assert_eq!(texel(2), [0x00, 0x7f, 0xfe, 0xff]);
        assert_eq!(texel(3), [0x7f, 0x00, 0xfe, 0xff]);
        // The mip goes through the same palette.
        assert_eq!(image.mips, vec![vec![0x80, 0xff, 0xfe, 0xff]]);
        // Plain P8 the same.
        assert!(
            stage_image(tags::PixelFormat::P8, indexed([0; 4]), 0, &Some(normals()))
                .unwrap()
                .1
        );
    }

    #[test]
    fn a_palettized_stage_without_its_palette_stays_on_the_d3d_path() {
        let p8 = tags::PixelFormat::P8Bump;
        let palette = |e: StageRefusal| matches!(e, StageRefusal::Here(_));
        assert!(palette(
            stage_image(p8, indexed([0; 4]), 1, &None).unwrap_err()
        ));
        // Stage 3 without its lightmap palette.
        assert!(palette(
            stage_image(p8, indexed([0; 4]), 3, &None).unwrap_err()
        ));
        // A palette of fewer entries than the indices can reach.
        assert!(palette(
            stage_image(p8, indexed([0; 4]), 0, &Some(normals()[..32].to_vec())).unwrap_err()
        ));
        // A direct format keeps its colours and needs no palette.
        let (image, expanded) =
            stage_image(tags::PixelFormat::Argb8888, indexed([9, 8, 7, 6]), 3, &None).unwrap();
        assert!(!expanded);
        assert_eq!(&image.rgba[..4], &[9, 9, 9, 0xff]);
    }

    #[test]
    fn a_decoded_image_is_released_once_its_upload_holds_it_alone() {
        let mut d = StageDecoder::new([None, None, None, None]);
        let mut images = StageImages::new();
        let key = (TagId(0xe000_0060), 0);
        d.take(&mut images, key, 0, &mut |pal| stage_image(tags::PixelFormat::Argb8888, indexed([1, 2, 3, 4]), 0, pal)).unwrap();
        // What the upload consumed: a handle on the cached storage.
        let upload = images[&key].clone();
        assert_eq!(upload.holders(), 2, "the cache and the upload's input");
        release_decoded(&mut images, &mut LayeredImages::new());
        assert!(images.is_empty());
        assert_eq!(upload.holders(), 1, "the cache holds no CPU copy");
        // Asked again, it decodes again into the emptied cache.
        let again = std::cell::Cell::new(0);
        d.take(&mut images, key, 0, &mut |pal| {
            again.set(again.get() + 1);
            stage_image(tags::PixelFormat::Argb8888, indexed([1, 2, 3, 4]), 0, pal)
        })
        .unwrap();
        assert_eq!(again.get(), 1);
        assert!(images.contains_key(&key));
    }

    #[test]
    fn one_palettized_image_expands_once_per_palette_it_is_sampled_through() {
        let lightmap: Vec<u32> = (0..256u32).map(|i| 0xff00_0000 | (i << 8)).collect();
        let mut d = StageDecoder::new([Some(normals()), Some(normals()), None, Some(lightmap.clone())]);
        let mut images = StageImages::new();
        let key = (TagId(0xe000_0050), 0);
        let decodes = std::cell::Cell::new(0);
        let p8 = |stage: usize, d: &mut StageDecoder, images: &mut StageImages| {
            d.take(images, key, stage, &mut |pal| {
                decodes.set(decodes.get() + 1);
                stage_image(tags::PixelFormat::P8, indexed([1, 2, 3, 4]), stage, pal)
            })
        };
        assert_eq!(p8(0, &mut d, &mut images), Ok(true));
        // Stage 3 holds another palette: its own expansion, no refusal.
        assert_eq!(p8(3, &mut d, &mut images), Ok(true));
        // Stage 1 shares stage 0's.
        assert_eq!(p8(1, &mut d, &mut images), Ok(true));
        assert_eq!(decodes.get(), 2);
        assert_eq!(d.stage_key(key, 0), key);
        assert_eq!(d.stage_key(key, 1), key);
        let at3 = d.stage_key(key, 3);
        assert_eq!(at3, (key.0, palette_variant(0, 3)));
        assert_eq!(images[&key].rgba[..4], [0x81, 0xfe, 0xfe, 0xff], "stage 0: entry 1 of its palette");
        assert_eq!(images[&at3].rgba[..4], [0x00, 0x01, 0x00, 0xff], "stage 3: entry 1 of the lightmap's");
        assert_eq!(d.used(), &[Some(normals()), Some(normals()), None, Some(lightmap)]);
        // A stage with no palette is still refused, named.
        let err = p8(2, &mut d, &mut images).unwrap_err();
        assert!(err.starts_with("stage 2 bitmap is palettized"), "{err}");
    }

    /// Studio's Coagulation drew no world: the sun cascades' cutouts
    /// (`crate::cutouts::world_cutouts`, their own image map) expanded a
    /// P8 image first, so the world's compile found the expansion recorded
    /// and put nothing in its own map; the program's stage then had no
    /// image and the material no program (`ProgramSet::dropped`).
    #[test]
    fn an_expansion_made_into_another_map_is_made_again_into_this_one() {
        let mut d = StageDecoder::new([Some(normals()), Some(normals()), None, None]);
        let key = (TagId(0xe000_0051), 0);
        let decodes = std::cell::Cell::new(0);
        let p8 = |stage: usize, d: &mut StageDecoder, images: &mut StageImages| {
            d.take(images, key, stage, &mut |pal| {
                decodes.set(decodes.get() + 1);
                stage_image(tags::PixelFormat::P8, indexed([1, 2, 3, 4]), stage, pal)
            })
        };
        let mut cutouts = StageImages::new();
        assert_eq!(p8(0, &mut d, &mut cutouts), Ok(true));
        let mut world = StageImages::new();
        // Stage 1 holds the same palette: the expansion's index, in this map.
        assert_eq!(p8(1, &mut d, &mut world), Ok(true));
        assert_eq!(decodes.get(), 2);
        let at1 = d.stage_key(key, 1);
        assert_eq!(at1, key);
        assert_eq!(world[&at1].rgba, cutouts[&key].rgba);
        // Asked again of this map, it is shared, and recorded once.
        assert_eq!(p8(0, &mut d, &mut world), Ok(true));
        assert_eq!(decodes.get(), 2);
        assert_eq!(d.expanded[&key].len(), 1);
    }
    #[test]
    fn concurrent_claims_of_one_key_decode_once_and_share_one_arc() {
        use std::sync::atomic::AtomicUsize;
        let table = OnceTable::<(u32, u32), Vec<u8>>::default();
        let decodes = AtomicUsize::new(0);
        let barrier = std::sync::Barrier::new(8);
        let results: Vec<_> = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..8)
                .map(|_| {
                    scope.spawn(|| {
                        barrier.wait();
                        table.get_or_decode((1, 0), || {
                            decodes.fetch_add(1, Ordering::SeqCst);
                            std::thread::sleep(std::time::Duration::from_millis(30));
                            vec![7; 16]
                        })
                    })
                })
                .collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });
        assert_eq!(decodes.load(Ordering::SeqCst), 1);
        assert!(results.iter().all(|(value, _)| Arc::ptr_eq(value, &results[0].0)));
        assert_eq!(results.iter().filter(|(_, claim)| *claim == Claim::Decoded).count(), 1);
        // The ones that came during the decode waited for it.
        assert!(results.iter().any(|(_, claim)| *claim == Claim::Waited));
        // Another key is its own decode; a later ask of the first shares.
        let (other, claim) = table.get_or_decode((1, 1), || vec![1]);
        assert_eq!((claim, other.len()), (Claim::Decoded, 1));
        assert_eq!(table.get_or_decode((1, 0), || unreachable!()).1, Claim::Shared);
    }

    #[test]
    fn the_table_lock_is_not_held_across_a_decode() {
        let table = OnceTable::<u32, u32>::default();
        // A decode that asks for another key of the same table.
        let (outer, _) = table.get_or_decode(1, || *table.get_or_decode(2, || 20).0 + 1);
        assert_eq!(*outer, 21);
    }

    #[test]
    fn a_cleared_table_decodes_again_while_askers_keep_what_they_took() {
        let table = OnceTable::<u32, u32>::default();
        let (first, _) = table.get_or_decode(1, || 10);
        table.clear();
        let (second, claim) = table.get_or_decode(1, || 11);
        assert_eq!((*first, *second, claim), (10, 11, Claim::Decoded));
    }

}
