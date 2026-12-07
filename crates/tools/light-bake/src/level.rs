//! The seam a converted level's bake comes through
//! (docs/engine/native-render/lighting/gpu-lightmaps.md, "Other games";
//! docs/dev/multi-game.md, "Seams").
//!
//! A Halo 2 BSP bakes onto its retail lightmap's pages and fits to them. A
//! level converted from another game keeps its own lighting in a bundle of
//! its own (a Halo 3 level's SH, docs/games/h3/lighting.md) and has no
//! retail page: its game crate implements [`LevelSource`] and the app
//! registers it ([`register`]). The CLI's bake reads the BSP's drawn
//! triangles and materials from the served map as it reads any BSP, and
//! asks the registered sources whether one claims it, by its materials'
//! content (rule 5: a stored Halo 3 shader's group, never the map's name).
//! The claiming source then gives what only it knows:
//!
//! | Asked | The source answers |
//! |---|---|
//! | [`OpenLevel::state`] | the state of its own lighting, folded into the bake's state hash (`lightmap_recipe::fitted_state`) |
//! | [`OpenLevel::materials`] | each material's bounce colour and glow |
//! | [`OpenLevel::receivers`] | the receivers' mesh and pages: its own charts, at its lightmap coordinates |
//! | [`OpenLevel::suns`] | its suns and their colours |
//! | [`OpenLevel::target`] | its own lighting's irradiance at a page point and normal: the fit's target |
//! | [`OpenLevel::write`] | the bundle the game draws, from our bake's pages in the common form ([`WorldPage`]) |
//!
//! Everything else is the bake's own: the geometry, the clusters and
//! their sky, the placed lights, the transport, the fit, the paths. This
//! module also holds the steps every source shares: the receivers of a
//! mesh's pages with their targets ([`texel_receivers`]) and our bake's
//! pages in the common form ([`world_pages`]).
use std::collections::VecDeque;
use std::path::Path;
use std::sync::{Arc, RwLock};

use content_hash::Sha256;
use level_packs::lightmap_bundle::{Basis, Bundle, Frame, Texel as BundleTexel, WorldSh};

use crate::receivers::{self, Mesh};
use crate::transport::{At, MAX_RECEIVERS, Receiver};
use crate::{Material, PageSpec, V3};

/// One drawn triangle of the BSP as the served map holds it: world
/// positions, the structure's vertex normals (`None` where the part has
/// none), the lightmap coordinates (stream `0x1f`), the BSP material index
/// and the cluster that draws it (`None` for an instance placement).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawnTri {
    pub p: [V3; 3],
    pub normal: Option<[V3; 3]>,
    pub lightmap_uv: [[f32; 2]; 3],
    pub material: u32,
    pub cluster: Option<u32>,
}

/// One of the BSP's materials: its tag's group, name and payload, the
/// root at its start.
#[derive(Clone, Debug, PartialEq)]
pub struct MaterialTag {
    pub group: [u8; 4],
    pub name: String,
    pub bytes: Vec<u8>,
}

/// Which BSP is baked, and where the data root is.
#[derive(Clone, Copy, Debug)]
pub struct LevelKey<'a> {
    pub map: &'a str,
    pub bsp: u16,
    pub structure_checksum: u32,
    pub map_checksum: u32,
    pub data_root: &'a Path,
}

/// A sun the level's own lighting names: unit, towards the sun, and its
/// colour in that lighting's units, which the fit scales.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LevelSun {
    pub direction: V3,
    pub colour: V3,
}

/// The receivers a source lays out: the mesh, its pages at their own size
/// (the bake scales them by the recipe's density), and what it noted.
#[derive(Clone, Debug, Default)]
pub struct LevelReceivers {
    pub mesh: Mesh,
    pub pages: Vec<PageSpec>,
    pub notes: Vec<String>,
}

/// A page of our bake in the common form: mip 0, row-major.
#[derive(Clone, Debug, PartialEq)]
pub struct WorldPage {
    pub index: u32,
    pub width: u32,
    pub height: u32,
    /// The bake's page size over the source's ([`LevelReceivers::pages`]):
    /// the recipe's density, 1, 2 or 4.
    pub scale: u32,
    pub texels: Vec<WorldSh>,
}

/// A kind of converted level the bake can take (a game crate's).
pub trait LevelSource: Send + Sync {
    /// Who it is, for the log.
    fn name(&self) -> &'static str;
    /// Whether the BSP whose materials are `materials` is one it bakes:
    /// by their content, never by the map's name.
    fn claims(&self, materials: &[MaterialTag]) -> bool;
    /// The level's own lighting for the BSP `key` names: an error says why
    /// it cannot be baked (no import beside the data root, say).
    fn open(&self, key: &LevelKey, materials: &[MaterialTag]) -> Result<Box<dyn OpenLevel>, String>;
}

/// One BSP's own lighting, open for a bake.
pub trait OpenLevel: Send + Sync {
    /// The state of the lighting the bake is fitted to.
    fn state(&self) -> Sha256;
    /// One bounce colour and glow per material of `tags`, in order.
    fn materials(&self, tags: &[MaterialTag]) -> Vec<Material>;
    /// The receivers' mesh and pages over the BSP's drawn `tris`.
    fn receivers(&self, tris: &[DrawnTri], materials: &[MaterialTag]) -> LevelReceivers;
    /// The level's suns, the live sun first.
    fn suns(&self) -> Vec<LevelSun>;
    /// The irradiance the level's own lighting gives unit world `normal` at
    /// `uv` of `page` (a page of [`Self::receivers`]), in its own units;
    /// `None` where it holds none.
    fn target(&self, page: u32, uv: [f32; 2], normal: V3) -> Option<V3>;
    /// The bundle the game draws: our bake's `pages` in the common form,
    /// laid out as the level's own lighting is, named `state_hash` and
    /// `tier`.
    fn write(&self, pages: &[WorldPage], key: &LevelKey, state_hash: Sha256, tier: &str) -> Result<Bundle, String>;
}

static SOURCES: RwLock<Vec<Arc<dyn LevelSource>>> = RwLock::new(Vec::new());

/// Adds `source` to the ones [`claiming`] asks. Each game's `register()`
/// calls this once; the app calls those at startup.
pub fn register(source: Arc<dyn LevelSource>) {
    let mut s = SOURCES.write().unwrap_or_else(|e| e.into_inner());
    if !s.iter().any(|o| o.name() == source.name()) {
        s.push(source);
    }
}

/// The first registered source that claims a BSP of `materials`; `None`
/// for a Halo 2 BSP, which bakes on its retail pages.
pub fn claiming(materials: &[MaterialTag]) -> Option<Arc<dyn LevelSource>> {
    SOURCES.read().unwrap_or_else(|e| e.into_inner()).iter().find(|s| s.claims(materials)).cloned()
}

/// A retail page's stored value of 255 as 1 (`cache::PAGE_UNIT`): the fit
/// reads its targets in stored units, so a source's irradiance, which is
/// the bundle's light, is taken times 255.
pub const STORED_PER_LIGHT: f32 = 255.0;

/// The receivers of `pages`' covered texels and their targets
/// ([`OpenLevel::target`], in stored units), at the first page level from
/// 0 up whose count is within [`MAX_RECEIVERS`]; and that level. A texel
/// in no cluster (`cluster_of` of its position lifted off its surface) is
/// left out.
pub fn texel_receivers(
    mesh: &Mesh,
    pages: &[PageSpec],
    cluster_of: &dyn Fn(V3) -> Option<u32>,
    target: &dyn Fn(u32, [f32; 2], V3) -> Option<V3>,
) -> (Vec<Receiver>, Vec<Option<V3>>, u32) {
    let mut level = 0;
    loop {
        let mut receivers = Vec::new();
        let mut targets = Vec::new();
        for p in pages {
            // Each level the one above halved, rounded up, as `page_fill` grids them.
            let size = p.size.map(|s| (0..level).fold(s, |s, _| s.div_ceil(2)).max(1));
            let page = receivers::raster(mesh, p.index, size);
            for (i, t) in page.texels.iter().enumerate() {
                if !t.covered() {
                    continue;
                }
                let (Some(normal), Some(flat)) = (crate::unit(t.normal), crate::unit(t.flat)) else { continue };
                let lifted: V3 = std::array::from_fn(|k| t.position[k] + flat[k] * 0.01);
                let Some(cluster) = cluster_of(lifted).or_else(|| cluster_of(t.position)) else { continue };
                let (x, y) = (i as u32 % size[0], i as u32 / size[0]);
                let uv = [(x as f32 + 0.5) / size[0] as f32, (y as f32 + 0.5) / size[1] as f32];
                receivers.push(Receiver {
                    position: t.position,
                    normal,
                    geometric: flat,
                    cluster,
                    chart: t.chart,
                    at: At::Texel { page: p.index, x: x as u16, y: y as u16 },
                });
                targets.push(target(p.index, uv, normal).map(|e| e.map(|c| c * STORED_PER_LIGHT)));
            }
        }
        if receivers.len() <= MAX_RECEIVERS || level >= 4 {
            return (receivers, targets, level);
        }
        level += 1;
    }
}

/// The frame of each texel of `page` of `mesh` at `size`: a covered
/// texel's own (`paths::frame_of`), an uncovered one the nearest covered
/// texel's (the bake fills those texels from their neighbours), the
/// floor's on a page with none covered.
pub fn page_frames(mesh: &Mesh, page: u32, size: [u32; 2]) -> Vec<Frame> {
    let raster = receivers::raster(mesh, page, size);
    let (w, h) = (size[0] as usize, size[1] as usize);
    let mut frames: Vec<Option<Frame>> = raster
        .texels
        .iter()
        .map(|t| {
            t.covered().then(|| {
                let (tangent, bitangent, normal) = crate::paths::frame_of(t);
                Frame { tangent, bitangent, normal }
            })
        })
        .collect();
    // Breadth first from every covered texel: each uncovered one takes the
    // frame of the first neighbour that reaches it.
    let mut queue: VecDeque<usize> = (0..frames.len()).filter(|&i| frames[i].is_some()).collect();
    while let Some(i) = queue.pop_front() {
        let f = frames[i];
        let (x, y) = (i % w, i / w);
        let mut visit = |j: usize| {
            if frames[j].is_none() {
                frames[j] = f;
                queue.push_back(j);
            }
        };
        if x > 0 {
            visit(i - 1);
        }
        if x + 1 < w {
            visit(i + 1);
        }
        if y > 0 {
            visit(i - w);
        }
        if y + 1 < h {
            visit(i + w);
        }
    }
    frames.into_iter().map(|f| f.unwrap_or(Frame::UP)).collect()
}

/// Our bake's pages (a [`Basis::Halo2`] bundle, `bundle`) in the common
/// form: mip 0 of each, every texel through its frame on `mesh`
/// ([`page_frames`] at the bake's page size, the mesh's UVs being the
/// page's whole square) with the manifest's suns' colours. `pages` are the
/// source's page sizes, which give each page's scale. The pages are laid
/// out as `mesh`'s coordinates are, the level's own: a texel of a page
/// whose charts the bake repacked (gpu-lightmaps.md, "Repacked charts")
/// reads the bundle's texel its centre remaps to (`Bundle::page_uv`).
pub fn world_pages(bundle: &Bundle, mesh: &Mesh, pages: &[PageSpec]) -> Result<Vec<WorldPage>, String> {
    if bundle.manifest.basis != Basis::Halo2 {
        return Err("our bake writes Halo 2 basis pages".into());
    }
    let colours: Vec<[f32; 3]> = bundle.manifest.suns.iter().map(|s| s.colour).collect();
    let mut out = Vec::with_capacity(bundle.pages.len());
    for p in &bundle.pages {
        let frames = page_frames(mesh, p.index, [p.width, p.height]);
        let mut texels = Vec::with_capacity(frames.len());
        for (i, frame) in frames.iter().enumerate() {
            let (x, y) = (i as u32 % p.width, i as u32 / p.width);
            let centre = [(x as f32 + 0.5) / p.width as f32, (y as f32 + 0.5) / p.height as f32];
            let packed = bundle.page_uv(p.index, centre).unwrap_or(centre);
            let texel = |v: f32, n: u32| ((v * n as f32).floor().max(0.0) as u32).min(n.saturating_sub(1));
            let at = BundleTexel { page: p.index, mip: 0, x: texel(packed[0], p.width), y: texel(packed[1], p.height) };
            let sample = bundle.sample(at).ok_or_else(|| format!("page {} has no texel {i}", p.index))?;
            texels.push(sample.world_sh(Some(frame), &colours).unwrap_or_default());
        }
        let scale = pages
            .iter()
            .find(|s| s.index == p.index)
            .map_or(1, |s| (p.width / s.size[0].max(1)).max(1));
        out.push(WorldPage { index: p.index, width: p.width, height: p.height, scale, texels });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::receivers::{MeshTri, Vertex};

    /// A floor quad at `z`, page 0, over the page's whole square.
    fn floor(z: f32) -> Mesh {
        let v = |x: f32, y: f32| Vertex { position: [x, y, z], normal: [0.0, 0.0, 1.0], tangent: [1.0, 0.0, 0.0, 1.0], uv: [x, y] };
        let tri = |a, b, c| MeshTri { v: [a, b, c], page: 0, chart: 0 };
        Mesh { tris: vec![tri(v(0.0, 0.0), v(1.0, 0.0), v(1.0, 1.0)), tri(v(0.0, 0.0), v(1.0, 1.0), v(0.0, 1.0))] }
    }

    /// A source claiming materials of one group.
    struct Group(&'static str, [u8; 4]);

    impl LevelSource for Group {
        fn name(&self) -> &'static str {
            self.0
        }
        fn claims(&self, materials: &[MaterialTag]) -> bool {
            materials.iter().any(|m| m.group == self.1)
        }
        fn open(&self, _: &LevelKey, _: &[MaterialTag]) -> Result<Box<dyn OpenLevel>, String> {
            Err("invented".into())
        }
    }

    fn tag(group: &[u8; 4]) -> MaterialTag {
        MaterialTag { group: *group, name: "m".into(), bytes: Vec::new() }
    }

    #[test]
    fn a_source_claims_a_bsp_by_its_materials_and_a_halo2_bsp_is_claimed_by_none() {
        register(Arc::new(Group("level test: rmsh", *b"rmsh")));
        register(Arc::new(Group("level test: rmsh", *b"rmsh")));
        assert_eq!(claiming(&[tag(b"shad"), tag(b"rmsh")]).map(|s| s.name()), Some("level test: rmsh"));
        assert!(claiming(&[tag(b"shad")]).is_none());
        assert_eq!(SOURCES.read().unwrap().iter().filter(|s| s.name() == "level test: rmsh").count(), 1, "registered once");
    }

    /// Every covered texel is a receiver with its target in stored units;
    /// a texel in no cluster is left out.
    #[test]
    fn a_pages_covered_texels_are_receivers_with_their_targets() {
        let mesh = floor(0.0);
        let pages = [PageSpec { index: 0, size: [4, 2] }];
        let (r, t, level) = texel_receivers(&mesh, &pages, &|p| (p[0] < 0.75).then_some(3), &|_, uv, n| Some([uv[0], uv[1], n[2]]));
        assert_eq!(level, 0);
        assert_eq!(r.len(), 6, "x = 0.125, 0.375, 0.625 in each of two rows");
        assert!(r.iter().all(|r| r.cluster == 3 && r.normal == [0.0, 0.0, 1.0]));
        assert_eq!(t[0], Some([0.125 * 255.0, 0.25 * 255.0, 255.0]));
    }

    /// Our bake's texel on a tilted page converts through the texel's own
    /// frame: on a floor the frame is the world's, so a texel of ambient
    /// alone gives the same light up as the bundle.
    #[test]
    fn our_pages_convert_through_each_texels_frame() {
        use level_packs::lightmap_bundle::{Level, Manifest, Page, rgb9e5_pack};
        let mesh = floor(0.0);
        let mut manifest = Manifest::new("m", 1, 2, 0, Sha256::of(b"s"), "standard", 2, Vec::new());
        manifest.transfer = Some(level_packs::lightmap_bundle::Transfer::Linear);
        let level = Level { ambient: vec![rgb9e5_pack([0.5, 0.25, 0.125]); 16], sh: [vec![[0; 4]; 16], vec![[0; 4]; 16], vec![[0; 4]; 16]], suns: Vec::new() };
        let bundle = Bundle { manifest, pages: vec![Page { index: 0, width: 4, height: 4, mips: vec![level], shade: None }], sh_pages: Vec::new(), streams: Vec::new() };
        let pages = world_pages(&bundle, &mesh, &[PageSpec { index: 0, size: [2, 2] }]).unwrap();
        assert_eq!((pages[0].width, pages[0].height, pages[0].scale), (4, 4, 2));
        let e = pages[0].texels[5].irradiance([0.0, 0.0, 1.0]);
        assert!(e.iter().zip([0.5, 0.25, 0.125]).all(|(a, b)| (a - b).abs() < 1e-2), "{e:?}");
    }

    #[test]
    fn an_uncovered_texel_takes_its_nearest_covered_neighbours_frame() {
        // The floor over the left half of the page only.
        let v = |x: f32, y: f32| Vertex { position: [x, y, 0.0], normal: [0.0, 0.0, 1.0], tangent: [0.0, 1.0, 0.0, 1.0], uv: [x * 0.5, y] };
        let tri = |a, b, c| MeshTri { v: [a, b, c], page: 0, chart: 0 };
        let mesh = Mesh { tris: vec![tri(v(0.0, 0.0), v(1.0, 0.0), v(1.0, 1.0)), tri(v(0.0, 0.0), v(1.0, 1.0), v(0.0, 1.0))] };
        let frames = page_frames(&mesh, 0, [4, 1]);
        assert!(frames.iter().all(|f| (f.tangent[1] - 1.0).abs() < 1e-5), "{frames:?}");
        assert!(page_frames(&mesh, 7, [2, 2]).iter().all(|f| *f == Frame::UP));
    }
}
