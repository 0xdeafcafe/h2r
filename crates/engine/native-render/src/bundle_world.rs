//! Our lightmap bundle on the GPU (docs/engine/native-render/lighting/gpu-lightmaps.md,
//! "What layer 3 draws"): a Halo 2 bundle page's six layers (`ambient`
//! `Rgb9e5Ufloat`, `red`, `green`, `blue` and the first sun `Rgba8Snorm`,
//! then the first sun's `shade` `Rg8Unorm`, a one-texel black layer where
//! the page has none, every mip) uploaded as textures, and the page's
//! arm block (`shaders::psh::LightmapArmBlock`, with the `shade` layer's
//! crop, scale and offset from page coordinates: [`page_block`]), bound
//! beside the world's lightmap
//! page in a program with `shaders::psh::PixelOptions::lightmap_arm`
//! ([`crate::program::ProgramSet::install_bundle`]). A batch drawn without
//! the bundle binds [`retail`]'s black layers and a block whose `w` is 0,
//! which draws the page.
//!
//! Each page binds its chart remap too ([`upload_remap`],
//! gpu-lightmaps.md, "Repacked charts"): the arm reads every layer at the
//! bundle page's coordinates through it, and the retail page at its own.
//! A page on retail's layout, and every group with no bundle page, binds
//! the identity ([`identity_remap`]).

use level_packs::lightmap_bundle::{Bundle, ChartRemap, Level, Page};
use shaders::psh::{LIGHTMAP_ARM_BINDINGS, LIGHTMAP_REMAP_BINDING, LightmapArmBlock};

/// One page's layers, the arm's block and the page's chart remap, as a
/// texture group binds them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BundleLayers {
    /// `ambient`, `red`, `green`, `blue`, `sun0`, `shade0`.
    pub views: [wgpu::TextureView; 6],
    pub block: wgpu::Buffer,
    /// The page's chart remap (`R32Uint`, [`upload_remap`]).
    pub remap: wgpu::TextureView,
    /// Dynamic's draw block of the batch's cluster
    /// ([`crate::cluster_light::DrawBlock`]); `None` binds the shared block,
    /// which is off (a branch program draws the arm).
    pub draw: Option<wgpu::Buffer>,
}

impl BundleLayers {
    /// The group entries at [`LIGHTMAP_ARM_BINDINGS`] and
    /// [`LIGHTMAP_REMAP_BINDING`].
    pub fn entries(&self) -> [wgpu::BindGroupEntry<'_>; 8] {
        let [a, r, g, b, s, shade, block] = LIGHTMAP_ARM_BINDINGS;
        let view = |binding, v| wgpu::BindGroupEntry { binding, resource: wgpu::BindingResource::TextureView(v) };
        [
            view(a, &self.views[0]),
            view(r, &self.views[1]),
            view(g, &self.views[2]),
            view(b, &self.views[3]),
            view(s, &self.views[4]),
            view(shade, &self.views[5]),
            wgpu::BindGroupEntry { binding: block, resource: self.block.as_entire_binding() },
            view(LIGHTMAP_REMAP_BINDING, &self.remap),
        ]
    }
}

/// The layout entries a program with the arm adds to its texture group.
pub fn layout_entries() -> [wgpu::BindGroupLayoutEntry; 8] {
    let [a, r, g, b, s, shade, block] = LIGHTMAP_ARM_BINDINGS;
    let texture = |binding| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    };
    [
        texture(a),
        texture(r),
        texture(g),
        texture(b),
        texture(s),
        texture(shade),
        wgpu::BindGroupLayoutEntry {
            binding: block,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: std::num::NonZeroU64::new(LightmapArmBlock::SIZE as u64),
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: LIGHTMAP_REMAP_BINDING,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Uint,
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        },
    ]
}

/// A chart remap as the arm reads it
/// (`level_packs::lightmap_bundle::packed::remap_texels`): one `R32Uint`
/// texture, no mips.
fn remap_texture(device: &wgpu::Device, queue: &wgpu::Queue, charts: &[ChartRemap], retail: [u32; 2], bundle: [u32; 2]) -> wgpu::TextureView {
    let r = level_packs::lightmap_bundle::packed::remap_texels(charts, retail, bundle);
    let bytes: Vec<u8> = r.words.iter().flat_map(|w| w.to_le_bytes()).collect();
    layer_texture(device, queue, r.width, r.height, wgpu::TextureFormat::R32Uint, 4, &[bytes], "bundle chart remap")
}

/// The remap that keeps retail's coordinates: what a page on retail's
/// layout, the sky groups and the no-bundle groups bind.
pub fn identity_remap(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::TextureView {
    remap_texture(device, queue, &[], [1, 1], [1, 1])
}

/// `page`'s chart remap under `bundle`'s repacked charts
/// (`Manifest::packed`): its retail page is the bundle page over the
/// manifest's scale.
pub fn upload_remap(device: &wgpu::Device, queue: &wgpu::Queue, bundle: &Bundle, page: &Page) -> wgpu::TextureView {
    let charts: Vec<ChartRemap> = bundle.manifest.packed.iter().filter(|c| c.page == page.index).copied().collect();
    let scale = u32::from(bundle.manifest.scale.max(1));
    let size = [page.width, page.height];
    remap_texture(device, queue, &charts, size.map(|v| (v / scale).max(1)), size)
}

/// The arm's block as a uniform buffer.
pub fn block(device: &wgpu::Device, block: LightmapArmBlock) -> wgpu::Buffer {
    gfx::churn::create_buffer_init(
        device,
        &wgpu::util::BufferInitDescriptor {
            label: Some("lightmap arm block"),
            contents: &block.to_bytes(),
            usage: wgpu::BufferUsages::UNIFORM,
        },
    )
}

/// [`block`] that a frame's writes may rewrite: the sky groups' (the
/// no-bake sun and gain each Dynamic frame) and a bundle page's Dynamic
/// block (the fade from the no-bake look).
pub fn block_writable(device: &wgpu::Device, block: LightmapArmBlock) -> wgpu::Buffer {
    gfx::churn::create_buffer_init(
        device,
        &wgpu::util::BufferInitDescriptor {
            label: Some("lightmap arm block (live)"),
            contents: &block.to_bytes(),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        },
    )
}

/// `block` with `page`'s `shade` layer: its crop's scale and offset from
/// page coordinates and its size, so the arm shades from the layer. A page
/// with none (or none for the first sun) keeps `block` as it is, and the
/// arm draws `sun.w` ([`upload_page`] binds it a one-texel layer).
pub fn page_block(page: &Page, block: LightmapArmBlock) -> LightmapArmBlock {
    match page.shade.as_ref().filter(|s| s.mips.first().is_some_and(|m| !m.is_empty())) {
        Some(s) => block.with_shade([page.width, page.height], s.crop, [s.width, s.height]),
        None => block,
    }
}

/// The texel bytes of `level`'s layer `n` (0 `ambient` ... 4 `sun0`): the
/// first sun's, or zero (no sun term) for a bundle with none.
fn layer_bytes(level: &Level, n: usize) -> Vec<u8> {
    let snorm = |v: &[[i8; 4]]| v.iter().flatten().map(|b| *b as u8).collect::<Vec<u8>>();
    match n {
        0 => level.ambient.iter().flat_map(|w| w.to_le_bytes()).collect(),
        1..=3 => snorm(&level.sh[n - 1]),
        _ => match level.suns.first() {
            Some(sun) => snorm(sun),
            None => vec![0; 4 * level.ambient.len()],
        },
    }
}

fn layer_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
    texel_bytes: u32,
    levels: &[Vec<u8>],
    label: &str,
) -> wgpu::TextureView {
    let t = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: levels.len().max(1) as u32,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (m, bytes) in levels.iter().enumerate() {
        let (w, h) = ((width >> m).max(1), (height >> m).max(1));
        gfx::churn::upload_bytes(bytes.len());
        queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &t, mip_level: m as u32, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            bytes,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(texel_bytes * w), rows_per_image: Some(h) },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
    }
    t.create_view(&wgpu::TextureViewDescriptor::default())
}

/// Which of a page's six layers (`ambient`, `red`, `green`, `blue`, `sun0`,
/// `shade0`) a Lighting mode reads from the baked page. Dynamic's arm reads
/// none of the vector, sun and shade layers (`program::layer_sources`: its
/// ambient is the live one, the rest a zero texel), so they are held only
/// while another value draws; the `ambient` is the live bounce's baked input
/// and is always held.
pub const fn layers_needed(dynamic: bool) -> [bool; 6] {
    [true, !dynamic, !dynamic, !dynamic, !dynamic, !dynamic]
}

/// What a switch of Lighting value does to the baked layers 1 to 5:
/// `Some(true)` reads them from the bundle's file and uploads them,
/// `Some(false)` drops them for the zero layer, `None` leaves them as they
/// are (`held` already is what `dynamic` needs).
pub const fn vectors_step(held: bool, dynamic: bool) -> Option<bool> {
    let want = layers_needed(dynamic)[1];
    if held == want { None } else { Some(want) }
}

/// The bundle at `path`, read again for a mode that reads its baked layers,
/// when it is still the one installed: its state hash is `state_hash`. A
/// file that is gone, unreadable or of another state is refused.
pub fn reread(path: &std::path::Path, state_hash: &content_hash::Sha256) -> Result<Bundle, String> {
    let bundle = Bundle::read(path).map_err(|e| format!("{} does not read ({e})", path.display()))?;
    if bundle.manifest.state_hash != *state_hash {
        return Err(format!("{} is another state ({}, not the installed {state_hash})", path.display(), bundle.manifest.state_hash));
    }
    Ok(bundle)
}

/// `page`'s `ambient` layer with all its mips.
pub fn upload_ambient(device: &wgpu::Device, queue: &wgpu::Queue, page: &Page) -> wgpu::TextureView {
    let levels: Vec<Vec<u8>> = page.mips.iter().map(|l| layer_bytes(l, 0)).collect();
    layer_texture(device, queue, page.width, page.height, wgpu::TextureFormat::Rgb9e5Ufloat, 4, &levels, "bundle ambient")
}

/// `page`'s `red`, `green`, `blue`, `sun0` and `shade0` layers (layers 1 to
/// 5) with all their mips. The `shade` layer is the first sun's over the
/// page's crop, or one black texel where the page has none
/// ([`page_block`] then tells the arm to draw `sun.w`).
pub fn upload_vectors(device: &wgpu::Device, queue: &wgpu::Queue, page: &Page) -> [wgpu::TextureView; 5] {
    const NAMES: [&str; 4] = ["bundle red", "bundle green", "bundle blue", "bundle sun"];
    let base: [wgpu::TextureView; 4] = std::array::from_fn(|k| {
        let levels: Vec<Vec<u8>> = page.mips.iter().map(|l| layer_bytes(l, k + 1)).collect();
        layer_texture(device, queue, page.width, page.height, wgpu::TextureFormat::Rgba8Snorm, 4, &levels, NAMES[k])
    });
    let [r, g, b, s] = base;
    let drawn = page.shade.as_ref().filter(|sh| sh.mips.first().is_some_and(|m| !m.is_empty()));
    let shade = match drawn {
        Some(sh) => {
            let levels: Vec<Vec<u8>> = sh.mips.iter().map(|m| m[0].iter().flatten().copied().collect()).collect();
            layer_texture(device, queue, sh.width, sh.height, wgpu::TextureFormat::Rg8Unorm, 2, &levels, "bundle shade")
        }
        None => layer_texture(device, queue, 1, 1, wgpu::TextureFormat::Rg8Unorm, 2, &[vec![0, 0]], "bundle shade (none)"),
    };
    [r, g, b, s, shade]
}

/// `page`'s six layers with all their mips. The page's size and its mips'
/// sizes are the bundle's, checked when it was read
/// (`level_packs::lightmap_bundle::Bundle::read`).
pub fn upload_page(device: &wgpu::Device, queue: &wgpu::Queue, page: &Page) -> [wgpu::TextureView; 6] {
    let a = upload_ambient(device, queue, page);
    let [r, g, b, s, shade] = upload_vectors(device, queue, page);
    [a, r, g, b, s, shade]
}

/// The layers Dynamic's arm binds in place of a page's baked ones
/// (dynamic-live-gi.md, "What Dynamic draws"; `program::layer_sources`):
/// a one-texel black `ambient`, which the arm does not read where its block
/// takes the live sky term (`LightmapArmBlock::with_sky_ambient`), and a
/// one-texel zero for the vector, sun and shade layers, so no baked texel
/// is read.
#[derive(Clone)]
pub struct DynamicLayers {
    pub ambient: wgpu::TextureView,
    pub zero: wgpu::TextureView,
    /// The identity chart remap ([`identity_remap`]).
    pub remap: wgpu::TextureView,
}

pub fn dynamic_layers(device: &wgpu::Device, queue: &wgpu::Queue) -> DynamicLayers {
    DynamicLayers {
        ambient: layer_texture(device, queue, 1, 1, wgpu::TextureFormat::Rgb9e5Ufloat, 4, &[vec![0; 4]], "dynamic ambient (unread)"),
        zero: layer_texture(device, queue, 1, 1, wgpu::TextureFormat::Rgba8Snorm, 4, &[vec![0; 4]], "dynamic zero layer"),
        remap: identity_remap(device, queue),
    }
}

/// Each device's [`retail`] layers.
static RETAIL: std::sync::Mutex<Vec<(wgpu::Device, BundleLayers)>> = std::sync::Mutex::new(Vec::new());

/// `device`'s black one-texel layers with the block that draws the page:
/// what a bundle program binds where no bundle is installed. Made at the
/// first call.
pub fn retail(device: &wgpu::Device, queue: &wgpu::Queue) -> BundleLayers {
    let mut all = RETAIL.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, l)) = all.iter().find(|(d, _)| d == device) {
        return l.clone();
    }
    let black = Level { ambient: vec![0], sh: [vec![[0; 4]], vec![[0; 4]], vec![[0; 4]]], suns: Vec::new() };
    let page = Page { index: 0, width: 1, height: 1, mips: vec![black], shade: None };
    let made = BundleLayers {
        views: upload_page(device, queue, &page),
        block: block(device, LightmapArmBlock::retail()),
        remap: identity_remap(device, queue),
        draw: None,
    };
    all.push((device.clone(), made.clone()));
    made
}

/// `device`'s [`retail`] layers, when made.
pub fn registered(device: &wgpu::Device) -> Option<BundleLayers> {
    let all = RETAIL.lock().unwrap_or_else(|e| e.into_inner());
    all.iter().find(|(d, _)| d == device).map(|(_, l)| l.clone())
}

/// Which light a world batch's lightmap stage drew
/// ([`crate::program::ProgramSet::lit_batch_pick`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LightmapSource {
    /// The retail page (also the group whose arm block draws the page).
    Retail,
    /// Our bundle, its sun shaded by the baked `V` (Retail, Vibey).
    Bundle,
    /// Our bundle, its sun cast live by the cascades (Dynamic).
    BundleLive,
    /// Dynamic on a BSP with no bundle of ours: the live sky term and the
    /// sky's own sun under the cascades (the no-bake path,
    /// `program::ProgramSet::install_sky`).
    Sky,
    /// The relight review's reconstructed pages.
    Relight,
}

impl LightmapSource {
    const ALL: [LightmapSource; 5] = [Self::Retail, Self::Bundle, Self::BundleLive, Self::Sky, Self::Relight];

    /// The name `lighting.state`'s `drawn` uses.
    pub fn name(self) -> &'static str {
        match self {
            Self::Retail => "retail",
            Self::Bundle => "bundle",
            Self::BundleLive => "bundle_live",
            Self::Sky => "sky",
            Self::Relight => "relight",
        }
    }
}

/// World draws of lightmapped parts, by [`LightmapSource`]: one walk's
/// count and the last whole walk's.
pub struct DrawTally {
    counting: [std::sync::atomic::AtomicU64; 5],
    drawn: [std::sync::atomic::AtomicU64; 5],
}

impl DrawTally {
    pub const fn new() -> Self {
        Self {
            counting: [const { std::sync::atomic::AtomicU64::new(0) }; 5],
            drawn: [const { std::sync::atomic::AtomicU64::new(0) }; 5],
        }
    }

    /// Counts `draws` world draws whose lightmap stage drew `source`.
    pub fn count(&self, source: LightmapSource, draws: usize) {
        self.counting[source as usize].fetch_add(draws as u64, std::sync::atomic::Ordering::Relaxed);
    }

    /// Closes the walk's count: [`Self::drawn`] reads it until the next call.
    pub fn publish(&self) {
        for (c, d) in self.counting.iter().zip(&self.drawn) {
            d.store(c.swap(0, std::sync::atomic::Ordering::Relaxed), std::sync::atomic::Ordering::Relaxed);
        }
    }

    /// The last whole walk's draws, by source.
    pub fn drawn(&self) -> Vec<(LightmapSource, u64)> {
        LightmapSource::ALL.iter().map(|&s| (s, self.drawn[s as usize].load(std::sync::atomic::Ordering::Relaxed))).collect()
    }
}

impl Default for DrawTally {
    fn default() -> Self {
        Self::new()
    }
}

/// The world's tally, counted as each world pass records its draws
/// (`GpuWorld::selection_packets`, `record_spans`) and closed at each
/// walk's start (`frame_graph`'s `Stepped::begin`), so
/// [`DrawTally::drawn`] is the last whole walk's. `lighting.state` reads it.
pub static DRAWN: DrawTally = DrawTally::new();

#[cfg(test)]
mod tests {
    use super::*;

    /// A switch reads the layers back only into a mode that reads them, and
    /// drops them only out of one that does not.
    #[test]
    fn a_switch_reads_or_drops_only_on_a_change() {
        assert_eq!(vectors_step(true, false), None, "Retail holding them keeps them");
        assert_eq!(vectors_step(false, true), None, "Dynamic without them keeps none");
        assert_eq!(vectors_step(true, true), Some(false), "Dynamic drops them");
        assert_eq!(vectors_step(false, false), Some(true), "Retail or Evolved reads them back");
    }

    fn written(state: u8, name: &str) -> std::path::PathBuf {
        use level_packs::lightmap_bundle::{Level, Manifest, Page, Transfer, rgb9e5_pack};
        let level = Level { ambient: vec![rgb9e5_pack([0.5; 3])], sh: [vec![[0; 4]], vec![[0; 4]], vec![[0; 4]]], suns: Vec::new() };
        let mut manifest = Manifest::new("reread", 0, 0, 0, content_hash::Sha256([state; 32]), "draft", 1, Vec::new());
        manifest.transfer = Some(Transfer::Linear);
        let bundle = Bundle { manifest, pages: vec![Page { index: 0, width: 1, height: 1, mips: vec![level], shade: None }], sh_pages: Vec::new(), streams: Vec::new() };
        let dir = std::env::temp_dir().join(format!("h2-reread-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("bundle.h2lm");
        bundle.write(&path).unwrap();
        path
    }

    /// The file is read again only while it is the installed bundle: a
    /// bundle whose state hash changed, or a missing file, is refused.
    #[test]
    fn a_bundle_whose_hash_changed_is_not_read_again() {
        let path = written(7, "hash");
        let read = reread(&path, &content_hash::Sha256([7; 32])).expect("the installed bundle reads");
        assert_eq!(read.pages.len(), 1);
        let why = reread(&path, &content_hash::Sha256([8; 32])).expect_err("another state is refused");
        assert!(why.contains("another state"), "{why}");
        std::fs::remove_file(&path).unwrap();
        assert!(reread(&path, &content_hash::Sha256([7; 32])).is_err(), "a missing file is refused");
        std::fs::remove_dir(path.parent().unwrap()).unwrap();
    }

    /// Dynamic holds the ambient alone; every other value holds all six.
    #[test]
    fn a_mode_needs_the_layers_it_reads() {
        assert_eq!(layers_needed(false), [true; 6], "Retail and Evolved read every baked layer");
        assert_eq!(layers_needed(true), [true, false, false, false, false, false], "Dynamic reads the live ambient and no baked vector, sun or shade");
    }

    /// A page's block carries its `shade` crop as the arm's scale and offset
    /// from page coordinates; a page with no layer keeps the whole-page
    /// block, whose `h.w` of 0 draws `sun.w`.
    #[test]
    fn a_pages_block_carries_its_crop_or_none() {
        use level_packs::lightmap_bundle::Shade;
        let level = Level { ambient: vec![0], sh: [vec![[0; 4]], vec![[0; 4]], vec![[0; 4]]], suns: Vec::new() };
        let mut page = Page { index: 3, width: 64, height: 32, mips: vec![level], shade: None };
        let base = LightmapArmBlock::bundle([1.0; 3], 4.0, false);
        assert_eq!(page_block(&page, base), base);
        assert_eq!(base.h[3], 0.0);
        // A layer with no sun is no layer.
        page.shade = Some(Shade { crop: [16, 8, 32, 16], width: 64, height: 32, mips: vec![vec![]] });
        assert_eq!(page_block(&page, base), base);
        page.shade = Some(Shade { crop: [16, 8, 32, 16], width: 64, height: 32, mips: vec![vec![vec![[0, 0]; 64 * 32]]] });
        let b = page_block(&page, base);
        assert_eq!(b.c, [2.0, 2.0, -0.5, -0.5]);
        assert_eq!(b.h, [64.0, 32.0, 1.0, 1.0]);
    }

    #[test]
    fn a_walk_publishes_its_draws_by_source() {
        let t = DrawTally::new();
        t.count(LightmapSource::Bundle, 3);
        t.count(LightmapSource::Retail, 2);
        t.count(LightmapSource::Bundle, 1);
        assert!(t.drawn().iter().all(|(_, n)| *n == 0), "nothing reads before the walk closes");
        t.publish();
        let d = t.drawn();
        let get = |s| d.iter().find(|(x, _)| *x == s).map(|(_, n)| *n).unwrap();
        assert_eq!(get(LightmapSource::Bundle), 4);
        assert_eq!(get(LightmapSource::Retail), 2);
        assert_eq!(get(LightmapSource::BundleLive), 0);
        t.publish();
        assert!(t.drawn().iter().all(|(_, n)| *n == 0), "a walk that drew nothing reads zero");
        assert_eq!(LightmapSource::ALL.map(LightmapSource::name), ["retail", "bundle", "bundle_live", "sky", "relight"]);
    }
}
