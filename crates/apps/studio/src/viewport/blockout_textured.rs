//! The block-out in real graphics (docs/apps/studio/blockout.md, "Base
//! textures" and "Lighting"): the built structure's faces pushed into a
//! [`Scene`] under each material's look, so the viewport draws them through
//! the batch pipelines that draw a retail level's structure
//! (`Viewport::set_brushed`), not through a pipeline of their own.
//!
//! | Step | Does |
//! |---|---|
//! | Looks | `dev` and unresolved shaders use the viewport's neutral surface. [`scenario_edit::scene::shader_looks`] reads resolved shaders from the base map or the map named in `materials.yaml`. |
//! | Surfaces | the build's faces and world-aligned texture coordinates share one 2.56-world-unit tile scale. |
//! | Quick | `content_kit::stage::light::bake_preview` lights the faces with a broad sun and sky fill, packed into one lightmap page: the template's `lights` with the document's `mood` over them ([`lights`]), the lights the build lights the map with. |
//!
//! Draft (the viewport's angle-shaded faces, `blockout::draft_faces`) is
//! drawn the moment the document builds; this runs on a thread of its own
//! and replaces it when it is ready. The viewport has no bump pass, so a
//! shader's bump map is not drawn.

use std::sync::mpsc;

use blockout_build::{Built, Mood, Starter};
use content_kit::stage::layout::{Layout, Light, Lights, Player};
use content_kit::stage::light::{self, Baked};
use scenario_edit::MapSource;
use scenario_edit::geometry::WorldPart;
use scenario_edit::scene::{Blend, Image, Look, Scene};

use crate::app::App;

/// The looks of a build's materials, in `report.materials` order, and the
/// scene holding their textures.
pub(crate) struct Resolution {
    pub scene: Scene,
    pub looks: Vec<Option<(Look, Blend)>>,
}

/// Where the shaders are read from: the disc maps the preview may open.
#[derive(Default)]
pub(crate) struct Sources {
    /// The document's base, a name in `maps`.
    pub base: Option<String>,
    /// Disc maps by name: the base and each set's.
    pub maps: Vec<(String, MapSource)>,
}

impl Sources {
    /// The maps `built` may read its shaders from, off the open source: the
    /// document's base and the map each set was picked from.
    pub fn of(app: &App, base: &str) -> Sources {
        let Some(source) = app.source() else {
            return Sources::default();
        };
        let mut wanted = vec![base.to_owned()];
        if let Ok(s) = Starter::builtin() {
            wanted.extend(s.maps.values().cloned());
        }
        let have = source.map_names();
        let mut maps: Vec<(String, MapSource)> = Vec::new();
        for want in wanted {
            let Some(name) = have.iter().find(|n| n.eq_ignore_ascii_case(&want)) else {
                continue;
            };
            if maps.iter().any(|(n, _)| n.eq_ignore_ascii_case(name)) {
                continue;
            }
            if let Ok((path, region)) = source.location(name) {
                maps.push((name.clone(), MapSource::region(path, region)));
            }
        }
        let base = maps
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(base))
            .map(|(n, _)| n.clone());
        Sources { base, maps }
    }

    fn get(&self, name: &str) -> Option<&MapSource> {
        self.maps
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, s)| s)
    }
}

/// What the textured preview came to, for the viewport and the tests.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Report {
    /// Materials of the build other than `dev`.
    pub shaders: usize,
    /// Those drawn with their own picture.
    pub textured: usize,
    /// Shader paths no map held (shown with the neutral surface).
    pub missing: Vec<String>,
    /// The Quick page's side in texels; `None` when the bake failed.
    pub quick: Option<u32>,
    /// Why the bake failed.
    pub quick_error: Option<String>,
}

pub(crate) struct Textured {
    pub scene: Scene,
    pub report: Report,
}

/// The template's `lights` block as the stage lights a day bay with it: the
/// sun and the sky fill, the layout of one bay.
pub(crate) fn quick_layout() -> Result<Layout, String> {
    let t = starter_map::Template::builtin().map_err(|e| e.to_string())?;
    let mut layout = t
        .layout(Player { height: 0.7, radius: 0.2 })
        .map_err(|e| e.to_string())?;
    layout.bays[0].light = Light::Day;
    Ok(layout)
}

/// [`quick_layout`] lit by `mood` over the template's `lights`
/// (`blockout_build::mood`); with none, the template's exactly.
pub(crate) fn quick_layout_lit(mood: Option<&Mood>) -> Result<Layout, String> {
    let mut layout = quick_layout()?;
    if let Some(m) = mood {
        m.apply(&mut layout.lights);
    }
    Ok(layout)
}

/// The lights a document lights with: the template's, its `mood` over
/// them. The look flow measures and previews under these.
pub(crate) fn lights(mood: Option<&Mood>) -> Result<Lights, String> {
    quick_layout_lit(mood).map(|l| l.lights)
}

fn shift(mut look: Look, by: usize) -> Look {
    look.texture = look.texture.map(|t| t + by);
    for layer in look.details.iter_mut().flatten() {
        layer.texture += by;
    }
    if let Some(mask) = look.mask.as_mut() {
        mask.texture += by;
    }
    look
}

/// The looks of `built`'s materials, read from `sources`: the base map
/// first, then the map each material's set was picked from.
pub(crate) fn resolve(built: &Built, sources: &Sources) -> Resolution {
    let paths = &built.report.materials;
    let starter = Starter::builtin().ok();
    let mut scene = Scene::default();
    let mut looks: Vec<Option<(Look, Blend)>> = vec![None; paths.len()];
    let mut pending: Vec<usize> = (0..paths.len()).filter(|&i| paths[i] != "dev").collect();
    for pass in 0..2 {
        // The map each pending material is asked of this pass.
        let ask = |i: usize| -> Option<String> {
            if pass == 0 {
                sources.base.clone()
            } else {
                starter
                    .as_ref()
                    .and_then(|s| s.map_of_path(&paths[i]))
                    .map(str::to_owned)
            }
        };
        let mut groups: Vec<(String, Vec<usize>)> = Vec::new();
        for &i in &pending {
            let Some(name) = ask(i) else { continue };
            match groups.iter_mut().find(|(n, _)| n.eq_ignore_ascii_case(&name)) {
                Some((_, v)) => v.push(i),
                None => groups.push((name, vec![i])),
            }
        }
        for (name, indices) in groups {
            let Some(source) = sources.get(&name) else { continue };
            let wanted: Vec<String> = indices.iter().map(|&i| paths[i].clone()).collect();
            let Ok((from, found)) = scenario_edit::scene::shader_looks(source, &wanted) else {
                continue;
            };
            let by = scene.textures.len();
            scene.textures.extend(from.textures);
            scene.lifts.extend(from.lifts);
            scene.clamped.extend(from.clamped.iter().map(|c| c + by));
            for (i, found) in indices.into_iter().zip(found) {
                if let Some((look, blend)) = found {
                    looks[i] = Some((shift(look, by), blend));
                }
            }
        }
        pending.retain(|&i| looks[i].is_none());
    }
    Resolution { scene, looks }
}

/// The scene the viewport draws for `built`: the faces under each
/// material's look, lit by `baked` when there is one.
pub(crate) fn assemble(built: &Built, from: Resolution, baked: Option<&Baked>) -> Textured {
    let Resolution { mut scene, looks } = from;
    let paths = &built.report.materials;
    let dev = Look::plain(None);
    // The Quick page, one texture every batch is lit by.
    let page = baked.map(|b| {
        let rgba = b
            .page
            .pixels
            .chunks(4)
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect();
        scene.lifts.push(1.0);
        scene.textures.push(Image { width: b.page.width, height: b.page.height, rgba });
        scene.textures.len() - 1
    });
    let report = Report {
        shaders: paths.iter().filter(|p| *p != "dev").count(),
        textured: looks.iter().flatten().count(),
        missing: paths
            .iter()
            .zip(&looks)
            .filter(|(p, l)| *p != "dev" && l.is_none())
            .map(|(p, _)| p.clone())
            .collect(),
        quick: baked.map(Baked::side),
        quick_error: None,
    };
    for (i, face) in built.brushed.mesh.faces.iter().enumerate() {
        let n = face.points.len();
        if n < 3 {
            continue;
        }
        let material = usize::from(built.brushed.material[i]);
        let (look, blend) = looks.get(material).copied().flatten().unwrap_or((dev, Blend::Opaque));
        let part = WorldPart {
            shader: map::TagId::NULL,
            transparent: false,
            positions: face.points.clone(),
            normals: vec![face.normal; n],
            uvs: face.uvs.clone(),
            tris: (1..n as u32 - 1).map(|k| [0, k, k + 1]).collect(),
            lightmap: None,
            lightmap_uvs: baked
                .map(|b| face.points.iter().map(|p| b.uv(i, *p)).collect())
                .unwrap_or_default(),
        };
        scene.world.push_look(&look, page, blend, &part);
    }
    Textured { scene, report }
}

/// Quick light over `built`'s faces, with the template's `lights` and
/// `mood` over them.
pub(crate) fn bake(built: &Built, mood: Option<&Mood>) -> Result<Baked, String> {
    let mut layout = quick_layout_lit(mood)?;
    layout.lights.fill = layout.lights.fill.map(|channel| channel * 1.35);
    layout.lights.sun.power *= 0.85;
    light::bake_preview(&layout, &built.brushed.mesh).map_err(|e| e.to_string())
}

/// The whole preview: looks from `sources`, Quick light over the faces. A
/// bake that fails still gives the textured faces, sun-lit, with the reason
/// in the report.
pub(crate) fn make(built: &Built, from: Resolution, mood: Option<&Mood>) -> Textured {
    let baked = bake(built, mood);
    let mut out = assemble(built, from, baked.as_ref().ok());
    out.report.quick_error = baked.err();
    out
}

/// What the preview is made from.
pub(crate) enum Looks {
    /// Shaders read from the disc's maps.
    Disc(Sources),
    /// Looks already made (the fixture's, in tests).
    #[cfg(test)]
    Made(Resolution),
}

/// The textured preview of the document, being made on a thread of its own
/// and ready when it is done.
#[derive(Default)]
pub(crate) struct Preview {
    job: Option<(u64, mpsc::Receiver<Textured>)>,
    ready: Option<(u64, Textured)>,
    /// What the last one drawn came to.
    pub shown: Option<Report>,
}

impl Preview {
    /// Starts the preview of `built`, which is revision `rev` of the
    /// document, lit by its `mood`; one still running is dropped.
    pub fn start(&mut self, rev: u64, built: Built, looks: Looks, mood: Option<Mood>) {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let from = match looks {
                Looks::Disc(sources) => resolve(&built, &sources),
                #[cfg(test)]
                Looks::Made(r) => r,
            };
            let _ = tx.send(make(&built, from, mood.as_ref()));
        });
        self.job = Some((rev, rx));
        self.ready = None;
    }

    /// Takes what a finished job made, if it is done.
    pub fn poll(&mut self) {
        if let Some((rev, rx)) = &self.job
            && let Ok(done) = rx.try_recv()
        {
            self.ready = Some((*rev, done));
            self.job = None;
        }
    }

    /// Waits for the running job (the headless shots and the tests).
    #[cfg(test)]
    pub fn wait(&mut self) {
        if let Some((rev, rx)) = self.job.take() {
            if let Ok(done) = rx.recv() {
                self.ready = Some((rev, done));
            }
        }
    }

    /// The finished preview, once.
    pub fn take(&mut self) -> Option<(u64, Textured)> {
        self.ready.take()
    }

    /// Nothing drawn, nothing running.
    pub fn clear(&mut self) {
        self.job = None;
        self.ready = None;
        self.shown = None;
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Looks for a build's materials without a disc: every shader its own
    /// procedural picture (a checker, a brick, a stripe) in the scene's
    /// textures, so the pipeline is the retail one over pixels of the test's
    /// own making.
    pub(crate) fn fixture_resolution(built: &Built) -> Resolution {
        let mut scene = Scene::default();
        let mut looks = Vec::new();
        for (i, path) in built.report.materials.iter().enumerate() {
            if path == "dev" {
                looks.push(None);
                continue;
            }
            let (w, h) = (64u32, 64u32);
            let tint = [
                [190u8, 120, 90],
                [90, 150, 200],
                [120, 190, 110],
                [200, 190, 100],
                [170, 110, 190],
            ][i % 5];
            let rgba: Vec<u8> = (0..w * h)
                .flat_map(|k| {
                    let (x, y) = (k % w, k / w);
                    let kind = i % 3;
                    let on = match kind {
                        0 => (x / 8 + y / 8) % 2 == 0,
                        1 => y % 16 < 2 || (x + (y / 16) * 8) % 32 < 2,
                        _ => x % 12 < 4,
                    };
                    let k = if on { 1.0 } else { 0.55 };
                    [(f32::from(tint[0]) * k) as u8, (f32::from(tint[1]) * k) as u8, (f32::from(tint[2]) * k) as u8, 255]
                })
                .collect();
            scene.lifts.push(1.0);
            scene.textures.push(Image { width: w, height: h, rgba });
            looks.push(Some((Look::plain(Some(scene.textures.len() - 1)), Blend::Opaque)));
        }
        Resolution { scene, looks }
    }

    fn courtyard_with(materials: &[(&str, &str)]) -> Built {
        let mut doc = starter_map::Template::named("courtyard")
            .expect("the courtyard template")
            .structure
            .expect("a structure");
        for (role, m) in materials {
            doc.materials.insert((*role).to_owned(), (*m).to_owned());
        }
        blockout_build::build(&doc, &Starter::builtin().unwrap()).expect("the courtyard builds")
    }

    #[test]
    fn the_quick_layout_is_one_day_bay_with_the_templates_lights() {
        let l = quick_layout().expect("the layout");
        assert_eq!(l.bays.len(), 1);
        assert_eq!(l.bays[0].light, Light::Day);
        assert!(l.lights.sun.power > 0.0);
    }

    /// The Quick page reads the document's mood: no mood is the template's
    /// page exactly; two moods over the same faces give two pages.
    #[test]
    fn the_quick_page_is_the_templates_without_a_mood_and_changes_with_one() {
        use blockout_build::mood::{Fill, Sun};
        let built = courtyard_with(&[]);
        let template = bake(&built, None).unwrap();
        assert_eq!(bake(&built, Some(&Mood::default())).unwrap().page.pixels, template.page.pixels);
        assert_eq!(quick_layout_lit(None).unwrap(), quick_layout().unwrap());
        let dusk = Mood {
            sun: Some(Sun { azimuth: 30.0, elevation: 12.0, color: [1.0, 0.55, 0.3], intensity: 0.8 }),
            fill: Some(Fill { color: [0.4, 0.5, 1.0], intensity: 0.2 }),
            sky: None,
        };
        let noon = Mood {
            sun: Some(Sun { azimuth: 200.0, elevation: 80.0, color: [1.0, 1.0, 0.95], intensity: 1.5 }),
            fill: Some(Fill { color: [0.8, 0.9, 1.0], intensity: 0.5 }),
            sky: None,
        };
        let a = bake(&built, Some(&dusk)).unwrap();
        let b = bake(&built, Some(&noon)).unwrap();
        assert_ne!(a.page.pixels, b.page.pixels, "two lights, two pages");
        assert_ne!(a.page.pixels, template.page.pixels);
        let l = lights(Some(&dusk)).unwrap();
        assert_eq!((l.sun.azimuth, l.sun.power), (30.0, 0.8));
        assert_eq!((l.flat, l.dark), (quick_layout().unwrap().lights.flat, quick_layout().unwrap().lights.dark));
    }

    #[test]
    fn faces_are_drawn_under_their_materials_looks_and_lit_by_the_quick_page() {
        let built = courtyard_with(&[
            ("floor", "starter/human_floor"),
            ("wall", "starter/human_wall"),
            ("trim", "starter/human_trim"),
        ]);
        assert!(built.report.materials.len() >= 2, "{:?}", built.report.materials);
        let from = fixture_resolution(&built);
        let t = make(&built, from, None);
        assert_eq!(t.report.quick_error, None);
        assert!(t.report.quick.is_some_and(|s| s.is_power_of_two()));
        assert_eq!(t.report.missing, Vec::<String>::new());
        assert_eq!(t.report.textured, t.report.shaders);
        let world = &t.scene.world;
        let indices: usize = world.batches.iter().map(|b| b.indices.len()).sum();
        assert_eq!(indices, 3 * built.report.triangles, "every triangle the build counted");
        assert!(world.batches.len() >= 2, "a batch a look: {}", world.batches.len());
        // Every batch is lit by the one page and reads coordinates inside it.
        let page = world.batches[0].lightmap.expect("lit by the Quick page");
        for b in &world.batches {
            assert_eq!(b.lightmap, Some(page));
            assert!(b.vertices.iter().all(|v| v.lightmap_uv.iter().all(|c| (0.0..=1.0).contains(c))));
            assert!(b.vertices.iter().all(|v| v.uv.iter().all(|c| c.is_finite())));
        }
        // The sun and the sky fill reach the faces: the page is not one grey.
        let baked = bake(&built, None).unwrap();
        let (lo, hi) = baked.page.pixels.chunks(4).fold((255u8, 0u8), |(l, h), p| (l.min(p[1]), h.max(p[1])));
        assert!(hi > lo, "the page has light and shade: {lo}..{hi}");
    }

    #[test]
    fn preview_lighting_adds_a_penumbra_to_courtyard_shadows() {
        let built = courtyard_with(&[]);
        let mesh = &built.brushed.mesh;
        let layout = quick_layout().unwrap();
        let hard = light::bake(&layout, mesh).unwrap();
        let soft = light::bake_preview(&layout, mesh).unwrap();
        assert!(mesh.faces.iter().enumerate().any(|(i, face)| {
            if face.normal[2] < 0.99 {
                return false;
            }
            let (cell, constant) = hard.cell(i);
            assert!(!constant);
            assert_eq!(soft.cell(i).0, cell);
            let pixels = || (cell.y..cell.y + cell.h).flat_map(|y| (cell.x..cell.x + cell.w).map(move |x| (x, y)));
            let levels = pixels().map(|(x, y)| hard.page.get(x, y)[0]);
            let (dark, lit) = levels.fold((255, 0), |(lo, hi), value| (lo.min(value), hi.max(value)));
            pixels().any(|(x, y)| {
                let value = soft.page.get(x, y)[0];
                value.saturating_sub(dark) > 4 && lit.saturating_sub(value) > 4
            })
        }), "a floor texel sees some of the sun through a shadow edge");
    }

    #[test]
    fn an_unresolved_shader_uses_the_neutral_surface_and_is_named() {
        let built = courtyard_with(&[("floor", "starter/human_floor")]);
        let from = resolve(&built, &Sources::default());
        assert!(from.looks.iter().all(Option::is_none));
        let t = assemble(&built, from, None);
        assert_eq!(t.report.textured, 0);
        assert!(t.report.missing.iter().any(|p| p.ends_with("panel_floor_rubber")), "{:?}", t.report.missing);
        assert!(t.scene.world.batches.iter().all(|b| b.lightmap.is_none()), "no Quick page: sun-lit");
        assert!(t.scene.world.batches.iter().all(|b| b.texture.is_none()));
    }

    #[test]
    fn dev_brushes_keep_the_neutral_surface_beside_textured_ones() {
        let built = courtyard_with(&[("floor", "starter/human_floor"), ("wall", "dev")]);
        let t = make(&built, fixture_resolution(&built), None);
        assert!(t.scene.world.batches.iter().any(|b| b.texture.is_none()));
        assert!(t.scene.world.batches.iter().any(|b| b.texture.is_some()));
    }

    #[test]
    fn a_look_shifted_by_a_scenes_textures_moves_every_layer() {
        use scenario_edit::scene::Layer;
        let mut look = Look::plain(Some(1));
        look.details[0] = Some(Layer { texture: 2, scale: [4.0, 4.0] });
        look.mask = Some(Layer { texture: 3, scale: [1.0, 1.0] });
        let s = shift(look, 10);
        assert_eq!(s.texture, Some(11));
        assert_eq!(s.details[0].map(|d| d.texture), Some(12));
        assert_eq!(s.mask.map(|m| m.texture), Some(13));
    }

    /// On the owner's disc: every pick of `materials.yaml` is a `shad` of
    /// the map its set was picked from, and it reads as a look with a base
    /// picture. `cargo xtask test -p studio -- --ignored disc_every_pick`.
    #[test]
    #[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
    fn disc_every_pick_resolves_on_the_disc_and_draws_textured() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let iso = std::env::var_os("H2_DISC").map_or_else(|| root.join("disc/halo2.iso"), std::path::PathBuf::from);
        let maps = MapSource::disc_maps(&iso).expect("the disc's maps");
        let starter = Starter::builtin().unwrap();
        for (set, members) in &starter.sets {
            let name = &starter.maps[set];
            let source = &maps.iter().find(|(n, _)| n == name).unwrap_or_else(|| panic!("{name} on the disc")).1;
            let paths: Vec<String> = members.iter().map(|m| starter.picks[m].clone().unwrap()).collect();
            let (scene, looks) = scenario_edit::scene::shader_looks(source, &paths).expect("the map reads");
            for (m, look) in members.iter().zip(&looks) {
                assert!(look.is_some(), "{m} ({}) is a shad of {name} with a picture", starter.picks[m].as_deref().unwrap());
            }
            assert!(!scene.textures.is_empty(), "{set}: textures decoded");
        }
    }

    /// The disc's real shaders on a block-out: the courtyard in each set's
    /// materials, read as the viewport reads them (the base's, else the set's
    /// map).
    #[test]
    #[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
    fn disc_the_courtyard_draws_with_real_shaders_in_every_set() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let iso = std::env::var_os("H2_DISC").map_or_else(|| root.join("disc/halo2.iso"), std::path::PathBuf::from);
        let maps = MapSource::disc_maps(&iso).expect("the disc's maps");
        let sources = Sources { base: None, maps };
        for set in ["human", "covenant", "forerunner"] {
            let built = courtyard_with(&[
                ("floor", &format!("starter/{set}_floor")),
                ("wall", &format!("starter/{set}_wall")),
                ("trim", &format!("starter/{set}_trim")),
            ]);
            let t = make(&built, resolve(&built, &sources), None);
            assert_eq!(t.report.missing, Vec::<String>::new(), "{set}");
            assert_eq!(t.report.textured, t.report.shaders, "{set}");
            assert!(t.report.quick.is_some(), "{set}: {:?}", t.report.quick_error);
        }
    }
}
