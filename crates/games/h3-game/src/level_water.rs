//! Halo 3's water as wave queries for the native tick: an imported level's,
//! and what a map's own items lay on any level (`placed`).
//!
//! ```text
//!  the BSP's imported pack and its maps ───────────────────────┐
//!  the map's water items ─┐                                    ├─> body ─> Bodies
//!  the level's file: its own water, its ground ─┴─> placed::lay ┘
//! ```
//!
//! The caller supplies the active BSP's identity and opens the level's file.
//! What is read is the same for every player of a map: its import, its items
//! and its file. No setting is, and neither is whether a player has Halo 3.

use std::{
    collections::{BTreeSet, HashMap},
    path::Path,
    sync::Arc,
};

use ::map::{Map, ResourceFile};
use level_packs::{
    imported_structure,
    texture_pack::{Pack as Textures, Texture},
    water_authored,
    water_pack::{Look, Pack, Surface, Underwater, map, param},
};
use level_water::surfaces::has_waves;
use sim_core::water::{Bodies, Corner, Shape, Texels, Volume, WaveBody, WaveLook, WaveSurface};

mod placed;

/// A level's file, and the files its geometry is read from: its own and the
/// shared ones.
pub type Files<R> = (Map<R>, Vec<(ResourceFile, Map<R>)>);

/// The BSP the simulation plays in.
#[derive(Clone, Copy, Debug)]
pub struct Playing<'a> {
    /// The loaded map's name, as its header has it.
    pub map: &'a str,
    pub bsp: u16,
    pub checksum: u32,
}

/// Every water of `playing` that has things float in it. `open` gives the
/// level's files; it is asked only when the map's items have water for this
/// level.
pub fn load<R: std::io::Read + std::io::Seek>(
    root: &Path,
    playing: Playing<'_>,
    open: impl FnOnce() -> Option<Files<R>>,
) -> Bodies {
    let bodies = Bodies::default();
    let items = water_authored::resolve_under(root, playing.map);
    for why in &items.problems {
        logging::warn!(target: "level_water", "the water of {}: {why}", playing.map);
    }
    let imported = imported(root, playing.bsp, playing.checksum);
    let level = || open().and_then(|files| placed::read(files, playing));
    let Some(laid) = placed::lay(&items.doc, playing, imported, level) else { return bodies };
    laid.register(&bodies, playing);
    bodies
}

impl placed::Laid {
    /// The import's water in the import's volumes, and what was laid in its
    /// own: neither is wet where only the other is.
    fn register(&self, bodies: &Bodies, playing: Playing<'_>) {
        let (own, placed) = self.pack.surfaces.split_at(self.own);
        let (settings, theirs) = self.pack.underwater.split_at(self.settings);
        let placed: Vec<Surface> = placed.iter().filter(|s| has_waves(&self.pack, s)).cloned().collect();
        // Water with no volume at all has nothing float in it, where somebody
        // laid it: an import from before there were volumes is wet all over.
        let floats = theirs.iter().any(|setting| !setting.volumes.is_empty());
        for (surfaces, settings) in [(own, settings), (if floats { &placed[..] } else { &[] }, theirs)] {
            let (body, skipped) = body(surfaces, &self.pack.looks, settings, &self.textures);
            if skipped > 0 {
                logging::info!(target: "level_water", "{} BSP {}: {skipped} water surfaces lack displacement or painted shape data", playing.map, playing.bsp);
            }
            if !body.surfaces.is_empty() {
                bodies.register(Arc::new(body.indexed()));
            }
        }
    }
}

/// The imported pack of a BSP and the maps its waves are read from. `None` for
/// a BSP no Halo 3 level came with, and where its maps are not there.
fn imported(root: &Path, bsp: u16, checksum: u32) -> Option<(Pack, Textures)> {
    let rejected = |path: &Path, error: &dyn std::fmt::Display| {
        logging::info!(target: "level_water", "{}: {error}", path.display());
    };
    let (water_path, pack) = imported_structure::water(root, bsp, checksum, rejected)?;
    let mut keys = BTreeSet::new();
    for look in pack
        .surfaces
        .iter()
        .filter_map(|s| pack.looks.get(usize::from(s.look)))
    {
        keys.insert(look.maps[map::DISPLACEMENT].key);
        if look.options.global_shape == 1 {
            keys.insert(look.maps[map::SHAPE].key);
        }
    }
    let Some((_, textures)) =
        imported_structure::textures(root, bsp, checksum, Some(&keys), rejected)
    else {
        logging::info!(target: "level_water", "{}: no texture pack for water simulation", water_path.display());
        return None;
    };
    Some((pack, textures))
}

/// A stacked texture's RGBA8 level 0 as slices: `layers` of 0 means an
/// array whose slices are its height over its width.
fn texels(t: &Texture, layers: u8, wrap: bool) -> Option<Texels> {
    let rgba = t.rgba_level(0)?;
    let n = if layers == 0 {
        (t.height / t.width.max(1)).max(1)
    } else {
        u32::from(layers)
    };
    Texels::new(t.width, t.height / n, n, rgba, wrap)
}

/// The wave values of `look`, from its pack values.
fn wave_look(look: &Look) -> WaveLook {
    let p = &look.params;
    let at = |i: usize, n: usize| -> Vec<f32> { p[i..i + n].to_vec() };
    let four = |i: usize| -> [f32; 4] { at(i, 4).try_into().expect("4") };
    WaveLook {
        displ_xform: four(param::DISPLACEMENT_XFORM),
        displ_scroll: [
            p[param::DISPLACEMENT_SCROLL],
            p[param::DISPLACEMENT_SCROLL + 1],
        ],
        slope_xform: four(param::SLOPE_XFORM),
        slope_scroll: [p[param::SLOPE_SCROLL], p[param::SLOPE_SCROLL + 1]],
        range: [
            p[param::DISPLACEMENT_RANGE],
            p[param::DISPLACEMENT_RANGE + 1],
            p[param::DISPLACEMENT_RANGE + 2],
        ],
        heights: [p[param::WAVE_HEIGHT], p[param::WAVE_HEIGHT_AUX]],
        chop: [
            p[param::CHOPPINESS],
            p[param::CHOPPINESS + 1],
            p[param::CHOPPINESS + 2],
        ],
        periods: [p[param::TIME_WARP_PERIOD], p[param::TIME_WARP_AUX_PERIOD]],
    }
}

/// The body of `surfaces` under `pack_looks`, in the volumes of `settings`,
/// the looks' maps from `textures`; and the surfaces left out (a look whose
/// displacement array or painted shape map the textures do not hold).
fn body(surfaces: &[Surface], pack_looks: &[Look], settings: &[Underwater], textures: &Textures) -> (WaveBody, usize) {
    // One look's maps, read once for every surface that draws with it.
    let mut looks: HashMap<u16, Option<(WaveLook, Arc<Texels>, Shape)>> = HashMap::new();
    let mut skipped = 0;
    let mut wet = Vec::new();
    for s in surfaces {
        let read = looks.entry(s.look).or_insert_with(|| {
            let look = pack_looks.get(usize::from(s.look))?;
            let m = look.maps[map::DISPLACEMENT];
            let array = texels(textures.get(m.key)?, m.layers, !m.clamp)?;
            let shape = match look.options.global_shape {
                1 => {
                    let sm = look.maps[map::SHAPE];
                    Shape::Painted(texels(textures.get(sm.key)?, 1, !sm.clamp)?)
                }
                2 => Shape::Depth(look.params[param::GLOBALSHAPE_INFLUENCE_DEPTH]),
                _ => Shape::None,
            };
            Some((wave_look(look), Arc::new(array), shape))
        });
        let Some((look, array, shape)) = read.clone() else {
            skipped += 1;
            continue;
        };
        wet.push(WaveSurface {
            look,
            array,
            shape,
            corners: s
                .vertices
                .iter()
                .map(|v| Corner {
                    position: v.position,
                    normal: v.normal,
                    uv: v.uv,
                    amplitude: v.water[0],
                    depth: v.water[1],
                    shape_uv: [v.water[6], v.water[7]],
                })
                .collect(),
            triangles: s.triangles.clone(),
        });
    }
    let volumes = settings.iter().flat_map(|setting| &setting.volumes);
    let volumes = volumes.map(|v| Volume { planes: v.planes.clone(), flow: v.flow }).collect();
    (WaveBody { surfaces: wet, volumes }, skipped)
}

#[cfg(test)]
mod tests {
    use super::*;
    use level_packs::texture_pack::{Curve, Format};
    use level_packs::water_pack::{MAPS, MapRef, Options, Surface, Vertex};
    use sim_core::water::{Wave, WaveSurfaces, displace, displacement_texel, game_seconds};

    const KEY: u64 = 0xd15b;

    fn body(pack: &Pack, textures: &Textures) -> (WaveBody, usize) {
        super::body(&pack.surfaces, &pack.looks, &pack.underwater, textures)
    }

    /// The water of a level no items are for.
    fn load(root: &Path, bsp: u16, checksum: u32) -> Bodies {
        super::load(root, Playing { map: "nowhere", bsp, checksum }, || None::<Files<std::io::Cursor<Vec<u8>>>>)
    }

    /// A 2x2-texel, two-slice array: slice 0 blue 0, slice 1 blue 255.
    fn array() -> Texture {
        let mut levels = Vec::new();
        let mut level0 = Vec::new();
        for slice in 0..2u8 {
            for _ in 0..4 {
                level0.extend_from_slice(&[0, 0, if slice == 0 { 0 } else { 255 }, 255]);
            }
        }
        levels.push(level0);
        Texture {
            key: KEY,
            width: 2,
            height: 4,
            format: Format::Rgba8,
            curve: Curve::Linear,
            levels,
        }
    }

    fn pack() -> (Pack, Textures) {
        let mut params = [0.0; param::COUNT];
        params[param::DISPLACEMENT_XFORM..param::DISPLACEMENT_XFORM + 4]
            .copy_from_slice(&[4.0, 4.0, 0.0, 0.0]);
        params[param::SLOPE_XFORM..param::SLOPE_XFORM + 4].copy_from_slice(&[2.0, 2.0, 0.25, 0.5]);
        params[param::SLOPE_SCROLL..param::SLOPE_SCROLL + 2].copy_from_slice(&[0.1, -0.2]);
        params[param::DISPLACEMENT_RANGE..param::DISPLACEMENT_RANGE + 3]
            .copy_from_slice(&[1.0, 1.0, 2.0]);
        params[param::WAVE_HEIGHT] = 1.0;
        params[param::WAVE_HEIGHT_AUX] = 0.5;
        params[param::CHOPPINESS..param::CHOPPINESS + 3].copy_from_slice(&[1.0, 1.0, 1.0]);
        params[param::TIME_WARP_PERIOD] = 4.0;
        params[param::TIME_WARP_AUX_PERIOD] = 5.0;
        let mut maps = [MapRef::default(); MAPS];
        maps[map::DISPLACEMENT] = MapRef {
            key: KEY,
            layers: 0,
            ..Default::default()
        };
        let look = Look {
            name: "w".into(),
            options: Options::default(),
            params,
            maps,
        };
        let vertex = |x: f32, y: f32| Vertex {
            position: [x, y, 10.0],
            uv: [x, y],
            normal: [0.0, 0.0, 1.0],
            water: [3.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            ..Default::default()
        };
        let surface = Surface {
            look: 0,
            page: -1,
            cluster: 0,
            vertices: vec![
                vertex(0.0, 0.0),
                vertex(8.0, 0.0),
                vertex(0.0, 8.0),
                vertex(8.0, 8.0),
            ],
            triangles: vec![[0, 1, 2], [3, 2, 1]],
        };
        (
            Pack {
                structure_checksum: 1,
                looks: vec![look],
                surfaces: vec![surface],
                ..Default::default()
            },
            Textures {
                structure_checksum: 1,
                textures: vec![array()],
            },
        )
    }

    /// The slice position `t` of a cycle `period` seconds long: the blue
    /// of the two-slice array there, 0 at slice 0 and 1 at slice 1, the
    /// slices mixed and wrapped.
    fn blue(position: f32) -> f32 {
        let s = position.fract() * 2.0;
        let (lo, f) = (s.floor() as usize % 2, s.fract());
        let v = |k: usize| if k == 0 { 0.0 } else { 1.0 };
        v(lo) + (v((lo + 1) % 2) - v(lo)) * f
    }

    /// The query against the CPU reference at fixed ticks: the surface's
    /// z plus the reference's displacement of the two fetches the slices
    /// of that time pick.
    #[test]
    fn the_height_query_follows_the_reference_at_fixed_ticks() {
        let (water, textures) = pack();
        let (body, skipped) = body(&water, &textures);
        assert_eq!(skipped, 0);
        for tick in [0u32, 30, 75, 120, 301] {
            let seconds = game_seconds(tick);
            let up = |period: f32| {
                displacement_texel(
                    [0.0, 0.0, blue((seconds / period).fract())],
                    [1.0, 1.0, 2.0],
                )[2]
            };
            let want = 10.0
                + displace(&Wave {
                    main: [0.0, 0.0, up(4.0)],
                    aux: [0.0, 0.0, up(5.0)],
                    heights: [1.0, 0.5],
                    scale: [4.0, 4.0],
                    amplitude: 3.0,
                    shape: [1.0, 1.0],
                    chop: [1.0; 3],
                })[2];
            let got = body.sample([3.0, 2.0, 10.0], tick).unwrap();
            assert!(
                (got.height - want).abs() < 1e-4,
                "tick {tick}: {} against {want}",
                got.height
            );
        }
    }

    /// A look the textures do not hold leaves its surfaces out, counted.
    #[test]
    fn a_surface_with_no_displacement_map_is_left_out() {
        let (water, mut textures) = pack();
        textures.textures.clear();
        let (body, skipped) = body(&water, &textures);
        assert_eq!((body.surfaces.len(), skipped), (0, 1));
    }

    /// Registering makes the level's waves answer the simulation's depth
    /// test, and a map change clears them.
    #[test]
    fn indexed_waves_answer_the_depth_test() {
        let (water, textures) = pack();
        let set = Bodies::default();
        let (b, _) = body(&water, &textures);
        set.register(Arc::new(b.indexed()));
        // At tick 0 both slices give -1. With UV scales (4, 4), the
        // rise is -1.5 * 3 / 4 = -1.125 above the surface at ten.
        let below = set.depth([3.0, 2.0, 5.0], 0).unwrap();
        assert!((below - 3.875).abs() < 1e-4, "{below}");
        set.clear();
        assert_eq!(set.depth([3.0, 2.0, 5.0], 0), None);
    }

    #[test]
    fn the_cpu_wave_transform_uses_displacement_scroll() {
        let (mut water, _) = pack();
        let look = &mut water.looks[0];
        look.params[param::DISPLACEMENT_XFORM..param::DISPLACEMENT_XFORM + 4]
            .copy_from_slice(&[1.0, 3.0, 0.0, 0.25]);
        look.params[param::DISPLACEMENT_SCROLL..param::DISPLACEMENT_SCROLL + 2]
            .copy_from_slice(&[1.0 / 30.0, -1.0 / 40.0]);
        assert_eq!(wave_look(look).main_xform(15.0), [1.0, 3.0, 0.5, 0.875]);
    }

    struct TempRoot(std::path::PathBuf);

    impl TempRoot {
        fn new() -> Self {
            use std::sync::atomic::{AtomicU64, Ordering};
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let serial = NEXT.fetch_add(1, Ordering::Relaxed);
            let root = std::env::temp_dir()
                .join(format!("h2-level-waves-{}-{serial}", std::process::id()));
            std::fs::create_dir(&root).unwrap();
            Self(root)
        }
    }

    impl Drop for TempRoot {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn selective_and_full_texture_readers_agree_on_the_imported_waves() {
        use level_packs::{texture_pack as tp, water_pack as wp};

        let root = TempRoot::new();
        let root = &root.0;
        let (mut water, textures) = pack();
        water.structure_checksum = 2;
        water.write(&wp::path_for(root, "first", 0)).unwrap();
        water.structure_checksum = 1;
        water.write(&wp::path_for(root, "second", 0)).unwrap();

        // A missing unrelated raw file makes both readers skip this
        // earlier pack, even though it also contains displacement pixels.
        let mut incomplete = textures.clone();
        let mut missing = array();
        missing.key = KEY + 1;
        missing.levels[0][0] = 123;
        let path = tp::raw_path(&tp::raw_dir(root), &missing.pixel_hash());
        incomplete.textures.push(missing);
        incomplete.write(&tp::path_for(root, "first", 0)).unwrap();
        std::fs::remove_file(path).unwrap();
        let desktop_path = tp::path_for(root, "second", 0);
        textures.write(&desktop_path).unwrap();

        let headless = load(root, 0, 1);
        let (path, full) = imported_structure::textures(root, 0, 1, None, |_, _| {}).unwrap();
        assert_eq!(path, desktop_path);
        let (desktop, skipped) = body(&water, &full);
        assert_eq!(skipped, 0);
        let desktop_waves = Bodies::default();
        desktop_waves.register(Arc::new(desktop.indexed()));

        let point = [3.0, 2.0, 5.0];
        let wet = headless.sample(point, 0).expect("a wet surface");
        assert!(wet.height > point[2]);
        assert_eq!(Some(wet), desktop_waves.sample(point, 0));
        assert!(load(root, 1, 1).is_empty(), "a dry BSP has no waves");
        assert!(
            load(root, 0, 2).is_empty(),
            "a missing matching texture pack has no waves"
        );

        let dry_textures = Textures {
            structure_checksum: 1,
            textures: Vec::new(),
        };
        dry_textures.write(&desktop_path).unwrap();
        assert!(
            load(root, 0, 1).is_empty(),
            "missing displacement leaves the surface out"
        );
    }
}
