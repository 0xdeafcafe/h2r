//! Local, display-only lightmaps. Validate both complete arms against the
//! resident BSP before publishing either to a native draw.
use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

use anyhow::{Context, Result, ensure};
use level_packs::lightmap_bundle::{self, Basis, Bundle};
use level_packs::relight;
use content_hash::Sha256;
use native_render::{gpu::Image, world::LightmapKey};

type Pages = HashMap<LightmapKey, Image>;

pub fn load(
    root: &Path,
    map: &str,
    index: u16,
    checksum: u32,
    map_checksum: u32,
    retail: &Pages,
) -> Result<Option<[Pages; 2]>, String> {
    let dir = root.join(relight::DIRECTORY);
    let map_checksum = crate::lightmap_state::native_checksum(Some(root), map, map_checksum);
    read(&dir, map, index, checksum, map_checksum, retail)
        .map_err(|e| format!("{}: {e:#}", dir.display()))
}

/// Where a BSP's lightmaps come from at its load
/// (docs/engine/native-render/lighting/gpu-lightmaps.md, "Install").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// The bundle whose state hash is the BSP's.
    Bundle,
    /// A bundle of the same map and structure whose state hash is not the
    /// BSP's (its lights or recipe changed since the bake, or the state
    /// could not be read): drawn, and named stale.
    Stale,
    /// No bundle: the retail lightmap.
    Retail,
}

impl Source {
    pub fn name(self) -> &'static str {
        match self {
            Source::Bundle => "bundle",
            Source::Stale => "stale",
            Source::Retail => "retail",
        }
    }
}

/// What the loader took for one BSP, and why.
pub struct Chosen {
    pub bundle: Option<Bundle>,
    pub source: Source,
    /// Why it is stale or retail; empty for a matching bundle.
    pub why: String,
    /// The bundle's file and its bytes.
    pub path: Option<std::path::PathBuf>,
    pub bytes: u64,
}

/// Our own lightmap bundle for `map`'s BSP `index`
/// (docs/engine/native-render/lighting/gpu-lightmaps.md, "What layer 3
/// draws"), from `<data>/lightmaps/<map>-bsp<N>/`, by the first that holds:
/// the bundle whose state hash is `expected`, a bundle of the same
/// structure marked stale, the retail lightmap. `expected` is the BSP's
/// state hash, or why it could not be taken. A BSP with a bundle does not
/// read a sun split. `root` is the runtime data directory (none: retail);
/// `held` is whether the BSP's rebake runs beside the game.
pub fn load_bundle(
    root: Option<&Path>,
    held: bool,
    map: &str,
    index: u16,
    checksum: u32,
    map_checksum: u32,
    expected: &Result<Sha256, String>,
) -> Chosen {
    let retail = |why: String| Chosen { bundle: None, source: Source::Retail, why, path: None, bytes: 0 };
    // A BSP whose rebake runs beside the game draws retail until the bake
    // ends, under every Lighting value (gpu-lightmaps.md, "Rebake from the
    // game"): no bundle is installed, so Dynamic takes its no-bundle path.
    if held {
        return retail(crate::rebake_job::BAKING_WHY.into());
    }
    let Some(root) = root else {
        return retail("no runtime data directory".into());
    };
    let Some(dir) = lightmap_bundle::path_for(root, map, index, &Sha256::of(b"")).parent().map(Path::to_owned) else {
        return retail("no bundle directory".into());
    };
    let map_checksum = crate::lightmap_state::native_checksum(Some(root), map, map_checksum);
    match read_bundle(&dir, map, index, checksum, map_checksum, expected.as_ref().ok()) {
        Ok(None) => retail(format!("no bundle in {}", dir.display())),
        Err(e) => retail(format!("{}: {e:#}", dir.display())),
        Ok(Some(picked)) => {
            let (source, why) = match (picked.stale, expected) {
                (false, _) => (Source::Bundle, String::new()),
                (true, Ok(_)) => (
                    Source::Stale,
                    format!(
                        "{} was baked for another state (the lights or the recipe changed)",
                        picked.name
                    ),
                ),
                (true, Err(e)) => (Source::Stale, format!("{} drawn unchecked: the state hash is not known ({e})", picked.name)),
            };
            Chosen { bundle: Some(picked.bundle), source, why, path: Some(picked.path), bytes: picked.bytes }
        }
    }
}

/// One BSP's bake as a world load takes it, the game's and Studio's alike
/// (docs/engine/native-render/world/level-world.md, "Our bake"): the BSP's
/// state hash and recipe, the bundle [`load_bundle`] picks, the live bounce
/// beside it ([`live_beside`]) and why that one is not taken.
pub struct LevelBake {
    pub expected: Result<Sha256, String>,
    pub recipe: Option<level_packs::lightmap_recipe::Recipe>,
    pub chosen: Chosen,
    pub live: Option<std::sync::Arc<level_packs::live_bounce::LiveBounce>>,
    pub live_why: Option<String>,
}

impl LevelBake {
    /// What the world's upload binds (`level_world::Baked`): the bundle
    /// with the live bounce, or none (the no-bake path).
    pub fn into_baked(self) -> Option<native_render::level_world::Baked> {
        let (live, path) = (self.live, self.chosen.path);
        self.chosen.bundle.map(|b| native_render::level_world::Baked { bundle: std::sync::Arc::new(b), live, path })
    }
}

/// BSP `index` of `level` (`name`, its structure `checksum`): its state
/// hash under the recipe stack of `checkout` and `root`
/// (`lightmap_state::expected_state`), the bundle [`load_bundle`] takes
/// from `root` (`held`: its rebake runs beside the game, retail meanwhile)
/// and the live bounce beside it.
pub fn level_bake<R: std::io::Read + std::io::Seek>(
    level: &mut map::Map<R>,
    index: u16,
    checksum: u32,
    checkout: &Path,
    root: Option<&Path>,
    held: bool,
) -> LevelBake {
    let (name, map_checksum) = {
        let header = level.header();
        (header.name.clone(), header.checksum)
    };
    let (expected, recipe) = crate::lightmap_state::expected_state(level, &name, checksum, map_checksum, checkout, root);
    let chosen = load_bundle(root, held, &name, index, checksum, map_checksum, &expected);
    let (live, live_why) = live_beside(&chosen, &name, index);
    LevelBake { expected, recipe, chosen, live, live_why }
}

/// The live sun's bounce beside `chosen`'s bundle
/// (docs/engine/native-render/lighting/live-bounce.md, "The live sun's
/// bounce"): Dynamic moves the sun's bounce with the live sun where it is
/// there, and keeps it baked where it is not. With it, why the bundle will
/// not take it (`ProgramSet::install_bundle`: another bundle's file, or a
/// bundle with no sun to move), or why it did not read.
pub fn live_beside(
    chosen: &Chosen,
    map: &str,
    index: u16,
) -> (Option<std::sync::Arc<level_packs::live_bounce::LiveBounce>>, Option<String>) {
    use level_packs::live_bounce::LiveBounce;
    let mut why = None;
    let live = chosen.bundle.as_ref().and(chosen.path.as_deref()).and_then(|path| {
        let at = LiveBounce::path_beside(path);
        if !at.is_file() {
            logging::info!(target: "native_world", "{map} BSP {index}: no live bounce beside the bundle; under Evolved and Dynamic the ambient stays baked (bake the BSP again for one)");
            return None;
        }
        match LiveBounce::read(&at) {
            Ok(lb) => Some(std::sync::Arc::new(lb)),
            Err(e) => {
                logging::warn!(target: "native_world", "{map} BSP {index}: the live bounce is refused ({e}); the sun's bounce stays baked");
                why = Some(format!("the live bounce file does not read ({e})"));
                None
            }
        }
    });
    if let (Some(lb), Some(b)) = (&live, &chosen.bundle) {
        if lb.state_hash != b.manifest.state_hash {
            why = Some(format!("the live bounce file is another bundle's ({})", lb.state_hash));
        } else if b.manifest.suns.is_empty() {
            why = Some("the bundle names no sun for the live bounce to move".to_owned());
        }
    }
    (live, why)
}

/// The bundle [`read_bundle`] took.
struct Picked {
    bundle: Bundle,
    name: String,
    path: std::path::PathBuf,
    bytes: u64,
    /// Its state hash is not the one asked for.
    stale: bool,
}

/// The `.h2lm` in `dir` to draw: of the Halo 2 bundles of this map and BSP
/// with both checksums, the one whose state hash is `expected` (of several,
/// the highest tier, then the newest), else the newest, stale. It is read
/// and verified (`Bundle::read`: magic, version, sizes, digests). A bundle
/// that fails is refused by name, and with it the BSP's bundles: the next
/// entry is retail.
fn read_bundle(
    dir: &Path,
    map: &str,
    index: u16,
    checksum: u32,
    map_checksum: u32,
    expected: Option<&Sha256>,
) -> Result<Option<Picked>> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Ok(None) };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().is_some_and(|e| e == lightmap_bundle::EXTENSION) {
            let modified = entry.metadata().and_then(|m| m.modified()).ok();
            found.push((modified, path));
        }
    }
    if found.is_empty() {
        return Ok(None);
    }
    // Newest first; a tie in time falls back to the name.
    found.sort_by(|a, b| b.cmp(a));
    let mut why = Vec::new();
    let mut candidates = Vec::new();
    for (_, path) in found {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        match Bundle::read_manifest(&path) {
            Err(e) => why.push(format!("{name}: {e}")),
            Ok(m) if m.basis != Basis::Halo2 => {}
            Ok(m) if m.bsp != index || !m.map.eq_ignore_ascii_case(map) => {
                why.push(format!("{name}: for {} BSP {}", m.map, m.bsp));
            }
            Ok(m) if m.structure_checksum != checksum || m.map_checksum != map_checksum => {
                why.push(format!("{name}: for another revision of {map} BSP {index}"));
            }
            // Its light is in the stored units of the retail page and would
            // draw 255 times over (gpu-lightmaps.md, "Units").
            Ok(m) if m.transfer.is_none() => why.push(format!("{name}: baked before page units; bake it again")),
            Ok(m) => candidates.push((name, path, m)),
        }
    }
    // The matching state's highest tier (the sort is stable: newest first
    // within a tier), else the newest of the structure.
    let matching = candidates
        .iter()
        .enumerate()
        .filter(|(_, (_, _, m))| Some(&m.state_hash) == expected)
        .max_by_key(|(i, (_, _, m))| (level_packs::lightmap_recipe::Tier::rank(&m.tier), std::cmp::Reverse(*i)))
        .map(|(i, _)| i);
    let (chosen, stale) = match matching {
        Some(i) => (i, false),
        None if !candidates.is_empty() => (0, true),
        None => anyhow::bail!("no bundle matches the BSP ({})", why.join("; ")),
    };
    let (name, path, _) = candidates.swap_remove(chosen);
    let bundle = Bundle::read(&path).with_context(|| format!("{name} refused"))?;
    ensure!(!bundle.pages.is_empty(), "{name} refused: it has no pages");
    for sun in &bundle.manifest.suns {
        let length = sun.direction.iter().map(|v| v * v).sum::<f32>().sqrt();
        ensure!(length.is_finite() && (length - 1.0).abs() < 1e-3, "{name} refused: a sun's direction is not a unit vector");
        ensure!(sun.colour.iter().all(|c| c.is_finite() && *c >= 0.0), "{name} refused: a sun's colour is not a colour");
    }
    let bytes = std::fs::metadata(&path).map_or(0, |m| m.len());
    Ok(Some(Picked { bundle, name, path, bytes, stale }))
}

/// The object lighting query's light from our bundle
/// (docs/engine/native-render/objects/native-objects.md, "Object
/// lighting"): where the frame's sample under an object reads a retail
/// lightmap page, the bundle's texel at the same page and coordinates, on
/// the flat normal: `ambient` plus the first sun's facing under its baked
/// `V`, the inputs the layer-3 arm lights with ([`Self::at`]). Under
/// Lighting Dynamic no baked texel is read ([`Self::at_dynamic`]). One
/// sample under the object, as retail's; installed for the BSP while its
/// bundle draws (`engine::sim_lightmap::bundle`, through `game-render`), read under the Lightmaps
/// row's Rebaked and under Dynamic.
pub struct ObjectLight {
    /// The bundle's manifest and page shapes with no texels: what
    /// `page_uv` and the transfer read.
    shape: Bundle,
    /// The first sun's `k`, as the arm's block carries it.
    suns: Vec<[f32; 3]>,
    /// Mip 0 of each page, by page index: all the `at` query reads of it.
    texels: std::collections::HashMap<u32, PageTexels>,
}

/// One page's mip 0, as the flat-normal query needs it: per texel the
/// baked `ambient` (`rgb9e5`, as stored) and the first sun's share
/// `max(0, z) V`, which the sun's `k` scales; the share is kept as the
/// two snorm8 bytes it is the product of (`z` low, `V` high: 2 bytes a
/// texel, not the 4 of the product), multiplied at the query, bit for bit
/// as before. A bundle with no sun keeps none (share 0).
/// [`lightmap_bundle::Sample::irradiance`] on the flat normal is
/// `ambient + k share` (the vectors vanish at `n = z`), so the live
/// ambient can stand in for the first.
struct PageTexels {
    ambient: Vec<u32>,
    share: Vec<u16>,
}

impl ObjectLight {
    /// Copies what the queries read out of `bundle` (page sizes, the first
    /// sun, the transfer, mip 0's flat-normal light); the bundle's texels
    /// are not kept, so the caller can drop the bundle after.
    pub fn new(bundle: &Bundle) -> Self {
        use lightmap_bundle::snorm8_unpack;
        let suns: Vec<[f32; 3]> = bundle.manifest.suns.first().map(|s| s.colour).into_iter().collect();
        let k = suns.first();
        let mut shape = Bundle::halo2(bundle.manifest.clone(), Vec::new());
        let mut texels = std::collections::HashMap::new();
        for p in &bundle.pages {
            let Some(l) = p.mips.first() else { continue };
            // A page index that repeats: the first answers, as the bundle's `find`.
            if texels.contains_key(&p.index) {
                continue;
            }
            shape.pages.push(lightmap_bundle::Page { index: p.index, width: p.width, height: p.height, mips: Vec::new(), shade: None });
            let share = match l.suns.first().filter(|_| k.is_some()) {
                Some(suns) => (0..l.ambient.len())
                    .map(|i| suns.get(i).map_or(0, |s| u16::from(s[2] as u8) | u16::from(s[3] as u8) << 8))
                    .collect(),
                None => Vec::new(),
            };
            texels.insert(p.index, PageTexels { ambient: l.ambient.clone(), share });
        }
        Self { shape, suns, texels }
    }

    /// Bytes of texel data kept (for the report and the tests).
    pub fn texel_bytes(&self) -> usize {
        self.texels.values().map(|t| t.ambient.len() * 4 + t.share.len() * 2).sum()
    }

    /// The light at (`u`, `v`) of page `page`, point sampled at mip 0 with
    /// the coordinates wrapped; `None` for a page the bundle lacks.
    pub fn at(&self, page: i32, u: f32, v: f32) -> Option<[f32; 3]> {
        self.at_live(page, u, v, native_render::live_bounce::live_ambient_at)
    }

    /// [`at`](Self::at) with the live ambient read through `live` (bundle
    /// page, x, y at mip 0): where it answers, it stands in for the bundle
    /// texel's `ambient`. The transfer encodes the sum, as for the bundle's.
    fn at_live(&self, page: i32, u: f32, v: f32, live: impl Fn(u32, u32, u32) -> Option<[f32; 3]>) -> Option<[f32; 3]> {
        use lightmap_bundle::{rgb9e5_unpack, snorm8_unpack};
        let page = u32::try_from(page).ok()?;
        let (x, y) = self.texel(page, u, v)?;
        let t = self.texels.get(&page)?;
        let p = self.shape.pages.iter().find(|p| p.index == page)?;
        let i = y as usize * p.width as usize + x as usize;
        let baked = rgb9e5_unpack(*t.ambient.get(i)?);
        let ambient = live(page, x, y).unwrap_or(baked);
        let share = t.share.get(i).map_or(0.0, |&b| {
            let (z, v) = (snorm8_unpack(b as u8 as i8), snorm8_unpack((b >> 8) as u8 as i8));
            z.max(0.0) * v
        });
        let k = self.suns.first().copied().unwrap_or([0.0; 3]);
        let light: [f32; 3] = std::array::from_fn(|c| ambient[c] + k[c] * share);
        Some(self.shape.manifest.transfer.map_or(light, |t| t.encode(light)))
    }

    /// The bundle page's texel (`x`, `y`) at retail coordinates (`u`, `v`)
    /// of `page`, wrapped (gpu-lightmaps.md, "Repacked charts").
    fn texel(&self, page: u32, u: f32, v: f32) -> Option<(u32, u32)> {
        let p = self.shape.pages.iter().find(|p| p.index == page)?;
        let at = |t: f32, n: u32| -> Option<u32> {
            let x = (t * n as f32).floor();
            x.is_finite().then(|| (x as i64).rem_euclid(i64::from(n.max(1))) as u32)
        };
        let [u, v] = self.shape.page_uv(page, [u, v])?;
        Some((at(u, p.width)?, at(v, p.height)?))
    }
}

impl ObjectLight {
    /// The light under Lighting Dynamic (dynamic-live-gi.md, "What Dynamic
    /// draws"), from no baked texel: the ambient is the live ambient the
    /// world draws at the page's texel (`live`: bundle page, x, y at mip
    /// 0), else the live sky term at the object's centre `point` (`sky`,
    /// `native_render::sky_visibility::ambient_at`), else none; the sun is
    /// the bundle's first sun's colour on the flat normal towards the live
    /// light `to_sun`, unshadowed, since the record's direct share takes
    /// the cascades' shadow on the GPU (`sun_world::direct_share`). The
    /// transfer encodes the sum, as for the bundle's.
    fn at_dynamic(
        &self, page: i32, u: f32, v: f32, point: Option<[f32; 3]>,
        live: impl Fn(u32, u32, u32) -> Option<[f32; 3]>, sky: impl Fn([f32; 3]) -> Option<[f32; 3]>, to_sun: Option<[f32; 3]>,
    ) -> [f32; 3] {
        let at = u32::try_from(page).ok().and_then(|page| self.texel(page, u, v).map(|(x, y)| (page, x, y)));
        let ambient = at.and_then(|(p, x, y)| live(p, x, y)).or_else(|| point.and_then(&sky)).unwrap_or([0.0; 3]);
        let k = self.suns.first().copied().unwrap_or([0.0; 3]);
        let facing = to_sun.map_or(0.0, |s| s[2].max(0.0));
        let light: [f32; 3] = std::array::from_fn(|c| ambient[c] + k[c] * facing);
        self.shape.manifest.transfer.map_or(light, |t| t.encode(light))
    }
}

/// What `engine::sim_lightmap::bundle::PageLight` asks of it; the game
/// (`game-render`) implements the trait over these three.
impl ObjectLight {
    pub fn light(&self, page: i32, u: f32, v: f32, point: Option<[f32; 3]>) -> Option<[f32; 3]> {
        if native_render::live_bounce::dynamic() {
            return Some(self.at_dynamic(
                page, u, v, point,
                native_render::live_bounce::live_ambient_at, native_render::sky_visibility::ambient_at, native_render::glamour::sun(),
            ));
        }
        if !native_render::options::lightmaps_rebaked() {
            return None;
        }
        self.at(page, u, v)
    }

    pub fn answers(&self) -> bool {
        native_render::options::lightmaps_rebaked() || native_render::live_bounce::dynamic()
    }

    pub fn variant(&self) -> u8 {
        u8::from(native_render::live_bounce::dynamic())
    }
}

/// The object lighting query's light on a BSP with no bundle of ours
/// under Lighting Dynamic (dynamic-live-gi.md, "No bake"): the live sky
/// term at the object's centre at the no-bake gain, as the world's arm
/// draws it there (`ProgramSet::install_sky`), plus, where the level's sky
/// names a sun (`sun`), that sun's `k` the world's arm drew the last frame
/// with (`native_render::nobake::k_now`) on the flat normal towards the
/// live light, unshadowed: the record's direct share takes the cascades'
/// shadow on the GPU (`sun_world::direct_share`), as with a bundle.
/// Silent under every other Lighting value, so Retail's and Evolved's
/// samples read the page.
pub struct SkyLight {
    /// The level's sky names a sun the no-bake path lights with.
    pub sun: bool,
}

impl SkyLight {
    pub fn light(&self, _page: i32, _u: f32, _v: f32, point: Option<[f32; 3]>) -> Option<[f32; 3]> {
        native_render::live_bounce::dynamic().then(|| {
            let sky = point.and_then(native_render::sky_visibility::ambient_at).unwrap_or([0.0; 3]);
            let k = if self.sun { native_render::nobake::k_now() } else { [0.0; 3] };
            Self::at(sky, native_render::nobake::sky_gain(), k, native_render::glamour::sun())
        })
    }

    /// The light from the sky term `sky` at `gain` and the sun's `k` on the
    /// flat normal (straight up) towards `to_sun` (none: no sun).
    fn at(sky: [f32; 3], gain: f32, k: [f32; 3], to_sun: Option<[f32; 3]>) -> [f32; 3] {
        let facing = to_sun.map_or(0.0, |s| s[2].max(0.0));
        std::array::from_fn(|c| sky[c] * gain + k[c] * facing)
    }

    pub fn answers(&self) -> bool {
        native_render::live_bounce::dynamic()
    }
}

fn read(
    dir: &Path,
    map: &str,
    index: u16,
    checksum: u32,
    map_checksum: u32,
    retail: &Pages,
) -> Result<Option<[Pages; 2]>> {
    let read = read_arms(dir, map, index, checksum, map_checksum, retail, [ON, OFF], None)?;
    Ok(read.map(|(_, pages)| pages))
}

/// One arm of a bundle: the name its PNGs carry and the digest its
/// manifest level records.
#[derive(Clone, Copy)]
struct Arm {
    name: &'static str,
    digest: fn(&relight::Level) -> Option<Sha256>,
}

const ON: Arm = Arm { name: "on", digest: |l| Some(l.on) };
const OFF: Arm = Arm { name: "off", digest: |l| Some(l.off) };

/// Whether a base page's two arms make the bundle matter, by their pixels.
type Changed = fn(&[u8], &[u8]) -> bool;

/// Reads both `arms` of every retail page in `retail` from `dir`, validating
/// each against the manifest and the resident BSP. `sun` selects a sun
/// bundle (its manifest names a sun) over a lamp's, and its test of a base
/// page's two arms; `None` is a lamp's: the arms differ.
#[allow(clippy::too_many_arguments)]
fn read_arms(
    dir: &Path,
    map: &str,
    index: u16,
    checksum: u32,
    map_checksum: u32,
    retail: &Pages,
    arms: [Arm; 2],
    sun: Option<Changed>,
) -> Result<Option<(relight::Manifest, [Pages; 2])>> {
    // Read the manifest once. Pixel digests catch a replaced directory
    // during a load, including mixtures of two fits for the same BSP.
    const LIMIT: u64 = 16 << 20;
    let manifest_path = dir.join(relight::MANIFEST);
    let file = File::open(&manifest_path).context("open lighting manifest")?;
    let mut bytes = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= LIMIT,
        "lighting manifest exceeds {LIMIT} bytes"
    );
    let mut manifest: relight::Manifest = serde_json::from_slice(&bytes)?;
    ensure!(
        manifest.format == relight::FORMAT,
        "unknown display lightmap format"
    );
    if manifest.bsp != index || !manifest.map.eq_ignore_ascii_case(map) {
        return Ok(None);
    }
    ensure!(
        manifest.sun.is_some() == sun.is_some(),
        "the installed bake is a {} split",
        if manifest.sun.is_some() { "sky light's" } else { "lamp's" }
    );
    ensure!(
        manifest.structure_checksum == checksum && manifest.map_checksum == map_checksum,
        "installed bake is for a different revision of {map} BSP {index}"
    );
    ensure!(
        !retail.is_empty(),
        "the active BSP has no native lightmap pages"
    );

    let mut levels = BTreeMap::new();
    for level in std::mem::take(&mut manifest.levels) {
        let key = LightmapKey {
            page: level.page,
            palette: Some(level.palette),
        };
        ensure!(
            levels.insert((key, level.mip), level).is_none(),
            "duplicate page/mip for {key:?}"
        );
    }
    let changed = sun.unwrap_or(|a, b| a != b);
    let mut result = [Pages::new(), Pages::new()];
    let mut any_changed = false;
    for (&key, image) in retail {
        let mut chains = [Vec::new(), Vec::new()];
        let (mut w, mut h) = (image.width, image.height);
        let chain = std::iter::once(&image.rgba).chain(&image.mips);
        for (mip, pixels) in chain.enumerate() {
            let mip = u32::try_from(mip)?;
            let record = levels
                .remove(&(key, mip))
                .with_context(|| format!("missing {key:?} mip {mip}"))?;
            let stem = relight::page_stem(key.page, key.palette.unwrap_or(u8::MAX), mip);
            ensure!(
                (record.width, record.height) == (w, h),
                "{stem}: dimensions differ"
            );
            ensure!(
                record.retail == Sha256::of(pixels),
                "{stem}: retail pixels differ from bake"
            );
            let suffix = if pixels.iter().skip(3).step_by(4).any(|&a| a != 255) {
                "-rgba"
            } else {
                ""
            };
            let mut read = [Vec::new(), Vec::new()];
            for (arm, out) in arms.iter().zip(read.iter_mut()) {
                let digest = (arm.digest)(&record)
                    .with_context(|| format!("{stem}: the manifest has no {} digest", arm.name))?;
                let path = dir.join(format!("{stem}-{}{suffix}.png", arm.name));
                *out = read_png(&path, w, h, pixels, digest)
                    .with_context(|| format!("read {}", path.display()))?;
            }
            any_changed |= mip == 0 && changed(&read[0], &read[1]);
            for (chain, rgba) in chains.iter_mut().zip(read) {
                chain.push((w, h, rgba));
            }
            w = (w / 2).max(1);
            h = (h / 2).max(1);
        }
        ensure!(
            levels.range((key, 0)..=(key, u32::MAX)).next().is_none(),
            "extra mip for {key:?}"
        );
        for (pages, chain) in result.iter_mut().zip(chains) {
            let replacement =
                Image::from_levels(chain).context("invalid replacement base image")?;
            ensure!(
                replacement.mips.len() == image.mips.len(),
                "invalid mip chain for {key:?}"
            );
            pages.insert(key, replacement);
        }
    }
    // The split also describes bindings for undrawn sections. Only the
    // pages present in the native BSP can demonstrate a switched lamp, or
    // hold a sun.
    let unchanged = if sun.is_some() {
        "the sun's direct page is black on every native base page".to_owned()
    } else {
        format!("placed lamp {} changes no native base page", manifest.placed_lamp)
    };
    ensure!(any_changed, "{unchanged}");
    Ok(Some((manifest, result)))
}

fn read_png(path: &Path, w: u32, h: u32, retail: &[u8], digest: Sha256) -> Result<Vec<u8>> {
    let file = File::open(path)?;
    let metadata = file.metadata()?;
    ensure!(metadata.is_file(), "expected a PNG file");
    // Size and allocations are bounded by the trusted resident page.
    let max_file = 65536 + 2 * retail.len() as u64;
    ensure!(metadata.len() <= max_file, "PNG exceeds page size budget");
    let mut reader = png::Decoder::new(BufReader::new(file)).read_info()?;
    let info = reader.info();
    ensure!(
        (info.width, info.height) == (w, h)
            && info.color_type == png::ColorType::Rgba
            && info.bit_depth == png::BitDepth::Eight
            && info.animation_control.is_none()
            && reader.output_buffer_size() == Some(retail.len()),
        "expected one {w} x {h} RGBA8 image"
    );
    let mut rgba = vec![0; retail.len()];
    reader.next_frame(&mut rgba)?;
    reader.finish()?;
    ensure!(
        Sha256::of(&rgba) == digest,
        "pixel digest differs from manifest"
    );
    ensure!(
        rgba.iter()
            .skip(3)
            .step_by(4)
            .eq(retail.iter().skip(3).step_by(4)),
        "alpha differs from retail"
    );
    Ok(rgba)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests_support::Temp;

    /// A one-page Halo 2 bundle of the invented BSP (map checksum 71,
    /// structure 89, BSP 1) written as `name` in `dir`.
    fn write_bundle(dir: &Path, name: &str, structure: u32) -> std::path::PathBuf {
        use lightmap_bundle::{Level, Manifest, Page, Sun, rgb9e5_pack};
        let sun = Sun { sky: 0, light: 0, direction: [0.0, 0.0, 1.0], colour: [0.5, 0.4, 0.3] };
        let mut manifest = Manifest::new("invented", 71, structure, 1, Sha256::of(name.as_bytes()), "draft", 1, vec![sun]);
        manifest.transfer = Some(lightmap_bundle::Transfer::Linear);
        let level = Level {
            ambient: vec![rgb9e5_pack([0.25; 3]); 2],
            sh: [vec![[0; 4]; 2], vec![[0; 4]; 2], vec![[0; 4]; 2]],
            suns: vec![vec![[0, 0, 127, 127]; 2]],
        };
        let page = Page { index: 4, width: 2, height: 1, mips: vec![level], shade: None };
        let path = dir.join(name);
        Bundle::halo2(manifest, vec![page]).write(&path).unwrap();
        path
    }

    /// The object query on an invented bundle: one sample under the object
    /// is the texel's ambient plus the first sun's facing under its `V`,
    /// on the flat normal; the coordinates wrap; a page the bundle lacks
    /// is retail's.
    /// With no bundle the object's light is the sky term at the no-bake
    /// gain and, where the sky names a sun, its `k` on the flat normal
    /// towards the live light: none from below the horizon, none with no
    /// sun (dynamic-live-gi.md, "No bake").
    #[test]
    fn the_object_query_with_no_bundle_takes_the_sky_term_and_the_live_sun() {
        let sky = [0.2, 0.25, 0.3];
        let k = [0.9, 0.8, 0.7];
        let noon = SkyLight::at(sky, 1.5, k, Some([0.0, 0.0, 1.0]));
        let low = SkyLight::at(sky, 1.5, k, Some([0.866_025_4, 0.0, 0.5]));
        let night = SkyLight::at(sky, 1.5, k, Some([0.0, 0.6, -0.8]));
        for c in 0..3 {
            assert!((noon[c] - (1.5 * sky[c] + k[c])).abs() < 1e-6);
            assert!((low[c] - (1.5 * sky[c] + 0.5 * k[c])).abs() < 1e-5, "the live sun's direction moves it");
            assert!((night[c] - 1.5 * sky[c]).abs() < 1e-6);
        }
        assert_eq!(SkyLight::at(sky, 1.0, k, None), sky, "no light noted: the sky term alone");
    }

    #[test]
    fn the_object_query_samples_the_bundles_ambient_and_sun() {
        use lightmap_bundle::{Level, Manifest, Page, Sun, rgb9e5_pack, rgb9e5_unpack, snorm8_unpack};
        let k = [0.5, 0.4, 0.3];
        let suns = vec![
            Sun { sky: 0, light: 0, direction: [0.0, 0.0, 1.0], colour: k },
            // A second sun the arm does not draw: no term here either.
            Sun { sky: 0, light: 1, direction: [0.0, 0.0, 1.0], colour: [9.0; 3] },
        ];
        let mut manifest = Manifest::new("invented", 71, 89, 1, Sha256::of(b"objects"), "draft", 1, suns);
        manifest.transfer = Some(lightmap_bundle::Transfer::Linear);
        let ambient = [[0.25, 0.125, 0.0625], [0.5, 0.25, 0.75]];
        // Texel 0 open and tilted from the sun, texel 1 under an occluder.
        let sun = [[40, 0, 100, 127], [0, 0, 127, 0]];
        let level = Level {
            ambient: ambient.iter().map(|a| rgb9e5_pack(*a)).collect(),
            sh: [vec![[30, -20, 10, 0]; 2], vec![[0; 4]; 2], vec![[0; 4]; 2]],
            suns: vec![sun.to_vec(), vec![[0, 0, 127, 127]; 2]],
        };
        let page = Page { index: 4, width: 2, height: 1, mips: vec![level], shade: None };
        let mut gamma = Bundle::halo2(manifest.clone(), vec![page.clone()]);
        gamma.manifest.transfer = Some(lightmap_bundle::Transfer::Gamma22);
        let gamma = ObjectLight::new(&gamma);
        let light = ObjectLight::new(&Bundle::halo2(manifest, vec![page]));
        let want = |x: usize| -> [f32; 3] {
            let a = rgb9e5_unpack(rgb9e5_pack(ambient[x]));
            let s = sun[x].map(snorm8_unpack);
            std::array::from_fn(|c| a[c] + k[c] * s[2].max(0.0) * s[3])
        };
        let close = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-6);
        let open = light.at(4, 0.25, 0.5).unwrap();
        assert!(close(open, want(0)), "{open:?} {:?}", want(0));
        assert!(open[0] > rgb9e5_unpack(rgb9e5_pack(ambient[0]))[0], "the sun lights the open texel");
        // A 2.2 transfer: the light as the retail page's value, as the arm draws it.
        assert!(close(gamma.at(4, 0.25, 0.5).unwrap(), want(0).map(|c| c.powf(1.0 / 2.2))));
        let shut = light.at(4, 0.75, 0.5).unwrap();
        assert!(close(shut, rgb9e5_unpack(rgb9e5_pack(ambient[1]))), "under the occluder: the ambient alone");
        assert!(close(light.at(4, 1.25, -0.5).unwrap(), want(0)), "the coordinates wrap");
        assert_eq!(light.at(3, 0.25, 0.5), None);
        assert_eq!(light.at(-1, 0.25, 0.5), None);
        // The live ambient stands in for the texel's ambient, the sun term
        // kept, the transfer after; where it is silent, the bundle's.
        let live = |page: u32, x: u32, y: u32| (page == 4 && x == 0 && y == 0).then_some([0.5, 0.5, 0.5]);
        let s = sun[0].map(snorm8_unpack);
        let sun_term: [f32; 3] = std::array::from_fn(|c| k[c] * s[2].max(0.0) * s[3]);
        let lit = light.at_live(4, 0.25, 0.5, live).unwrap();
        assert!(close(lit, std::array::from_fn(|c| 0.5 + sun_term[c])), "{lit:?}");
        let lit = gamma.at_live(4, 0.25, 0.5, live).unwrap();
        assert!(close(lit, std::array::from_fn(|c| (0.5 + sun_term[c]).powf(1.0 / 2.2))), "{lit:?}");
        assert!(close(light.at_live(4, 0.75, 0.5, live).unwrap(), want(1)), "texel 1: no live answer");
        assert_eq!(light.at(4, f32::NAN, 0.5), None);

        // Under Dynamic no baked texel: the live ambient where the world
        // draws one, else the live sky term at the object's centre, plus
        // the first sun on the flat normal towards the live sun, unshadowed
        // (the GPU shadows the record's direct share). Texel 1's baked
        // ambient and occluded V are never read.
        let sky = |p: [f32; 3]| (p[2] > 0.0).then_some([0.1, 0.2, 0.3]);
        let up_sun = Some([0.0, 0.6, 0.8]);
        let dynamic = light.at_dynamic(4, 0.25, 0.5, Some([0.0, 0.0, 1.0]), live, sky, up_sun);
        assert!(close(dynamic, std::array::from_fn(|c| 0.5 + k[c] * 0.8)), "the live ambient: {dynamic:?}");
        let dynamic = light.at_dynamic(4, 0.75, 0.5, Some([0.0, 0.0, 1.0]), live, sky, up_sun);
        assert!(close(dynamic, std::array::from_fn(|c| [0.1, 0.2, 0.3][c] + k[c] * 0.8)), "the sky term: {dynamic:?}");
        let dynamic = light.at_dynamic(4, 0.75, 0.5, Some([0.0, 0.0, -1.0]), live, sky, None);
        assert_eq!(dynamic, [0.0; 3], "under a roof with no sun: dark, not the baked ambient");
        let dynamic = light.at_dynamic(3, 0.25, 0.5, Some([0.0, 0.0, 1.0]), live, sky, None);
        assert!(close(dynamic, [0.1, 0.2, 0.3]), "a page the bundle lacks: the sky term, not retail's page");
    }

    /// The slim query answers as the bundle's own samples do, for the
    /// non-Dynamic sample (`Sample::irradiance` on the flat normal, the
    /// live ambient in the ambient's place) and the Dynamic one, on a
    /// bundle with two pages and mips; it keeps mip 0 only, 6 bytes a texel.
    #[test]
    fn the_slim_object_light_answers_as_the_bundle_does() {
        use lightmap_bundle::{Level, Manifest, Page, Sun, Texel, rgb9e5_pack};
        let k = [0.5, 0.4, 0.3];
        let sun = Sun { sky: 0, light: 0, direction: [0.0, 0.0, 1.0], colour: k };
        let mut manifest = Manifest::new("invented", 71, 89, 1, Sha256::of(b"slim"), "draft", 1, vec![sun]);
        manifest.transfer = Some(lightmap_bundle::Transfer::Gamma22);
        let level = |w: usize, h: usize, seed: i8| Level {
            ambient: (0..w * h).map(|i| rgb9e5_pack([0.1 + i as f32 * 0.03, 0.2, 0.05 * seed as f32])).collect(),
            sh: [vec![[30, -20, 10, 0]; w * h], vec![[5; 4]; w * h], vec![[0; 4]; w * h]],
            suns: vec![(0..w * h).map(|i| [40, i as i8 * 3, 100 - i as i8 * 9, (i as i8 * 17).wrapping_sub(20)]).collect()],
        };
        let pages = vec![
            Page { index: 2, width: 4, height: 2, mips: vec![level(4, 2, 1), level(2, 1, 1)], shade: None },
            Page { index: 7, width: 2, height: 2, mips: vec![level(2, 2, 3)], shade: None },
        ];
        let bundle = Bundle::halo2(manifest, pages);
        let slim = ObjectLight::new(&bundle);
        assert_eq!(slim.texel_bytes(), (6 + 4) * 8, "mip 0 only, ambient (4) and share (2) a texel");
        let close = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-6);
        let live = |page: u32, x: u32, y: u32| (page == 2 && x == 1 && y == 1).then_some([0.7, 0.6, 0.5]);
        let silent = |_: u32, _: u32, _: u32| None;
        for (page, w, h) in [(2, 4u32, 2u32), (7, 2, 2)] {
            for y in 0..h {
                for x in 0..w {
                    let (u, v) = ((x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32);
                    for live in [&silent as &dyn Fn(u32, u32, u32) -> Option<[f32; 3]>, &live] {
                        let mut s = bundle.sample(Texel { page, mip: 0, x, y }).unwrap();
                        if let (lightmap_bundle::Sample::Halo2 { ambient, .. }, Some(l)) = (&mut s, live(page, x, y)) {
                            *ambient = l;
                        }
                        let want = {
                            let light = s.irradiance([0.0, 0.0, 1.0], &[k]);
                            bundle.manifest.transfer.unwrap().encode(light)
                        };
                        let got = slim.at_live(page as i32, u, v, live).unwrap();
                        assert!(close(got, want), "page {page} ({x},{y}): {got:?} vs {want:?}");
                    }
                }
            }
        }
        // Dynamic reads no baked texel: it answers the same from the slim copy.
        let sky = |_: [f32; 3]| Some([0.1, 0.2, 0.3]);
        let d = slim.at_dynamic(2, 0.375, 0.75, Some([0.0, 0.0, 1.0]), live, sky, Some([0.0, 0.0, 1.0]));
        let want: [f32; 3] = std::array::from_fn(|c| [0.7, 0.6, 0.5][c] + k[c]);
        assert!(close(d, want.map(|c| c.powf(1.0 / 2.2))), "{d:?}");
        assert_eq!(slim.at(9, 0.5, 0.5), None);
    }

    #[test]
    fn a_matching_bundle_is_read_and_none_there_is_none() {
        let dir = Temp::new();
        let state = Sha256::of(b"a.h2lm");
        assert!(read_bundle(&dir.0.join("absent"), "invented", 1, 89, 71, Some(&state)).unwrap().is_none());
        assert!(read_bundle(&dir.0, "invented", 1, 89, 71, Some(&state)).unwrap().is_none(), "no .h2lm: no bundle, nothing to say");
        write_bundle(&dir.0, "a.h2lm", 89);
        let picked = read_bundle(&dir.0, "INVENTED", 1, 89, 71, Some(&state)).unwrap().expect("read");
        assert!(!picked.stale, "its state is the BSP's");
        assert_eq!(picked.bundle.pages[0].index, 4);
        assert_eq!(picked.bundle.manifest.suns[0].colour, [0.5, 0.4, 0.3]);
        assert!(picked.bytes > 0);
    }

    /// A Halo 2 bundle that names no transfer was baked in the retail
    /// page's stored units, and would draw 255 times over: refused by name.
    #[test]
    fn a_bundle_baked_before_page_units_is_refused() {
        let dir = Temp::new();
        let path = write_bundle(&dir.0, "old.h2lm", 89);
        let mut old = Bundle::read(&path).unwrap();
        old.manifest.transfer = None;
        old.write(&path).unwrap();
        let Err(why) = read_bundle(&dir.0, "invented", 1, 89, 71, None) else { panic!("an old bundle was taken") };
        let why = why.to_string();
        assert!(why.contains("old.h2lm: baked before page units"), "{why}");
    }

    /// A version 2 bundle (no `shade` layers) is refused by name, with the
    /// words that say to bake it again: the BSP draws retail
    /// (lighting-tiers.md, "Density per page").
    #[test]
    fn a_version_2_bundle_is_refused_by_name_and_the_bsp_draws_retail() {
        let dir = Temp::new();
        let path = write_bundle(&dir.0, "v2.h2lm", 89);
        let mut bytes = std::fs::read(&path).unwrap();
        bytes[4..8].copy_from_slice(&2u32.to_le_bytes());
        std::fs::write(&path, bytes).unwrap();
        let Err(why) = read_bundle(&dir.0, "invented", 1, 89, 71, None) else { panic!("a version 2 bundle was taken") };
        let why = format!("{why:#}");
        assert!(why.contains("v2.h2lm") && why.contains("version 2") && why.contains("bake it again"), "{why}");
    }

    /// A bundle of the same structure for another state is taken, stale;
    /// with the matching one there too, the matching one is taken however
    /// old it is.
    #[test]
    fn a_stale_bundle_is_taken_as_stale_and_a_match_wins() {
        let dir = Temp::new();
        let old = write_bundle(&dir.0, "old-state.h2lm", 89);
        let picked = read_bundle(&dir.0, "invented", 1, 89, 71, Some(&Sha256::of(b"new-state.h2lm"))).unwrap().expect("read");
        assert!(picked.stale);
        assert_eq!(picked.name, "old-state.h2lm");
        assert_eq!(picked.path, old);
        // Unknown state: drawn, stale.
        assert!(read_bundle(&dir.0, "invented", 1, 89, 71, None).unwrap().unwrap().stale);
        // The matching bundle, written first and so older, still wins.
        std::fs::remove_file(&old).unwrap();
        write_bundle(&dir.0, "new-state.h2lm", 89);
        std::thread::sleep(std::time::Duration::from_millis(20));
        write_bundle(&dir.0, "old-state.h2lm", 89);
        let picked = read_bundle(&dir.0, "invented", 1, 89, 71, Some(&Sha256::of(b"new-state.h2lm"))).unwrap().unwrap();
        assert!(!picked.stale);
        assert_eq!(picked.name, "new-state.h2lm");
    }

    #[test]
    fn a_refused_bundle_is_none_with_its_reason() {
        let dir = Temp::new();
        let state = Some(Sha256::of(b"bad.h2lm"));
        let read = |d: &Path| read_bundle(d, "invented", 1, 89, 71, state.as_ref());
        // Another revision of the BSP: named, not drawn.
        write_bundle(&dir.0, "old.h2lm", 88);
        let why = format!("{:#}", read(&dir.0).err().expect("refused"));
        assert!(why.contains("old.h2lm: for another revision"), "{why}");
        // A layer that fails its digest refuses the bundle by name.
        let path = write_bundle(&dir.0, "bad.h2lm", 89);
        let mut bytes = std::fs::read(&path).unwrap();
        *bytes.last_mut().unwrap() ^= 1;
        std::fs::write(&path, bytes).unwrap();
        let why = format!("{:#}", read(&dir.0).err().expect("refused"));
        assert!(why.contains("bad.h2lm refused") && why.contains("digest"), "{why}");
        // A file that is no bundle at all.
        std::fs::remove_file(&path).unwrap();
        std::fs::write(dir.0.join("junk.h2lm"), b"not a bundle").unwrap();
        let why = format!("{:#}", read(&dir.0).err().expect("refused"));
        assert!(why.contains("junk.h2lm"), "{why}");
    }

    struct Bake {
        dir: Temp,
        retail: Pages,
        manifest: relight::Manifest,
    }

    impl Bake {
        fn new() -> Self {
            let dir = Temp::new();
            let mut levels = Vec::new();
            let mut pages = Pages::new();
            for palette in [2, 3] {
                let key = LightmapKey { page: 4, palette: Some(palette) };
                let mut chain = Vec::new();
                for (mip, width) in [(0, 2), (1, 1)] {
                    let alpha = if palette == 2 { 255 } else { 37 };
                    let retail = [80, 21, palette, alpha].repeat(width as usize);
                    let on = [79, 21, palette, alpha].repeat(width as usize);
                    let off = [19, 21, palette, alpha].repeat(width as usize);
                    let direct = [61, 0, 0, alpha].repeat(width as usize);
                    let stem = relight::page_stem(key.page, palette, mip);
                    let suffix = if alpha == 255 { "" } else { "-rgba" };
                    for (arm, rgba) in [("on", &on), ("off", &off), ("direct", &direct)] {
                        let path = dir.0.join(format!("{stem}-{arm}{suffix}.png"));
                        assets::png::write_rgba(File::create(path).unwrap(), width, 1, rgba)
                            .unwrap();
                    }
                    levels.push(relight::Level {
                        page: key.page,
                        palette,
                        mip,
                        width,
                        height: 1,
                        retail: Sha256::of(&retail),
                        on: Sha256::of(&on),
                        off: Sha256::of(&off),
                        direct: Some(Sha256::of(&direct)),
                    });
                    chain.push((width, 1, retail));
                }
                pages.insert(key, Image::from_levels(chain).unwrap());
            }
            Self {
                dir,
                retail: pages,
                manifest: relight::Manifest {
                    format: relight::FORMAT.into(),
                    map: "invented".into(),
                    map_checksum: 71,
                    bsp: 1,
                    structure_checksum: 89,
                    placed_lamp: 4,
                    sun: None,
                    levels,
                },
            }
        }

        fn open(&self) -> Result<Option<[Pages; 2]>> {
            let path = self.dir.0.join(relight::MANIFEST);
            std::fs::write(path, serde_json::to_vec(&self.manifest)?)?;
            read(&self.dir.0, "invented", 1, 89, 71, &self.retail)
        }
    }

    #[test]
    fn binds_each_palette_and_mip_preserving_alpha_and_retail_pixels() {
        let bake = Bake::new();
        let [on, off] = bake.open().unwrap().unwrap();
        for (&key, retail) in &bake.retail {
            let (a, b) = (&on[&key], &off[&key]);
            assert_eq!((a.rgba[0], b.rgba[0], retail.rgba[0]), (79, 19, 80));
            assert_eq!(b.mips[0], [19, 21, key.palette.unwrap(), retail.rgba[3]]);
            assert_eq!(&a.rgba[1..4], &retail.rgba[1..4]);
        }
    }

    #[test]
    fn rejects_wrong_revision_or_source_pixels_and_ignores_unrelated_bsp() {
        let mut bake = Bake::new();
        bake.manifest.bsp = 0;
        assert!(bake.open().unwrap().is_none());
        bake.manifest.bsp = 1;
        bake.manifest.map = "other".into();
        assert!(bake.open().unwrap().is_none());
        bake.manifest.map = "invented".into();
        bake.manifest.structure_checksum += 1;
        assert!(bake.open().is_err());
        bake.manifest.structure_checksum -= 1;
        bake.manifest.map_checksum += 1;
        assert!(bake.open().is_err());
        bake.manifest.map_checksum -= 1;
        bake.manifest.levels[0].retail = Sha256::of(b"stale");
        assert!(bake.open().is_err());
    }

    /// A sky light's split (the sun's indirect and direct pages, which
    /// Lighting Dynamic no longer draws) is not read as a lamp's.
    #[test]
    fn a_sun_split_is_not_read_as_a_lamps() {
        let mut bake = Bake::new();
        bake.manifest.sun = Some(relight::Sun { direction: [0.0, 0.6, 0.8] });
        let path = bake.dir.0.join(relight::MANIFEST);
        std::fs::write(path, serde_json::to_vec(&bake.manifest).unwrap()).unwrap();
        let wrong = read(&bake.dir.0, "invented", 1, 89, 71, &bake.retail).unwrap_err();
        assert!(format!("{wrong:#}").contains("sky light's split"), "{wrong:#}");
    }

    #[test]
    fn rejects_a_mis_sized_or_swapped_display_page() {
        let mut bake = Bake::new();
        bake.manifest.levels[0].height += 1;
        assert!(
            bake.open()
                .unwrap_err()
                .to_string()
                .contains("dimensions differ")
        );
        bake.manifest.levels[0].height -= 1;
        let path = bake.dir.0.join("g0-page4-pal2-mip0-on.png");
        assets::png::write_rgba(File::create(&path).unwrap(), 1, 1, &[1; 4]).unwrap();
        assert!(format!("{:#}", bake.open().unwrap_err()).contains("expected one 2 x 1"));
        assets::png::write_rgba(File::create(&path).unwrap(), 2, 1, &[1; 8]).unwrap();
        assert!(format!("{:#}", bake.open().unwrap_err()).contains("pixel digest differs"));
        std::fs::remove_file(path).unwrap();
        assert!(bake.open().is_err());
    }

    #[test]
    fn refuses_both_arms_on_missing_extra_corrupt_or_duplicate_mip() {
        let mut bake = Bake::new();
        let level = bake.manifest.levels.pop().unwrap();
        assert!(bake.open().is_err());
        bake.manifest.levels.push(level);
        bake.manifest.levels[3].mip = 0;
        assert!(bake.open().unwrap_err().to_string().contains("duplicate"));
        bake.manifest.levels[3].mip = 1;
        let mut extra = bake.manifest.levels[3].clone();
        extra.mip = 2;
        bake.manifest.levels.push(extra);
        assert!(bake.open().unwrap_err().to_string().contains("extra mip"));
        bake.manifest.levels.pop();
        let path = bake.dir.0.join("g0-page4-pal3-mip1-off-rgba.png");
        std::fs::write(&path, b"truncated").unwrap();
        assert!(bake.open().is_err());
        // Even a well-formed replacement with a matching digest must retain alpha.
        let altered = [19, 21, 3, 255];
        assets::png::write_rgba(File::create(path).unwrap(), 1, 1, &altered).unwrap();
        bake.manifest.levels[3].off = Sha256::of(&altered);
        assert!(format!("{:#}", bake.open().unwrap_err()).contains("alpha differs"));
    }
}
