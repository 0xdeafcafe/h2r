//! The material's silhouette at a ray hit. Use its layer-10 depth implementation
//! (world 2, model 1). Evaluate cutouts with the CPU pixel interpreter at LOD 0.
use anyhow::{Context, Result, bail, ensure};
use assets::{Level, ResourceFiles};
use gfx::state::{CompareFunc, RenderState};
use gfx::xdk::{HALO2_BUILD, RenderStateTable};
use map::{Map, TagId};
use shaders::psh::{AlphaFunc, PixelOptions, PixelShaderDef, TexMode, TextureDim, interp};
use std::{
    collections::HashMap,
    io::{Read, Seek},
    sync::Arc,
};
use tags_material::{PassSelection, ShaderLibrary, TextureSource};

pub(super) enum Coverage {
    Solid,
    Mask(Box<Mask>),
    Empty,
}

impl Coverage {
    pub fn covers(&self, uv: [f32; 2]) -> bool {
        match self {
            Self::Empty => false,
            Self::Solid => true,
            Self::Mask(mask) => mask.covers(uv),
        }
    }
}

struct Texture {
    image: Arc<Level>,
    address: [u8; 2],
    border: [f32; 4],
    linear: bool,
    transform: [f32; 4],
}

impl Texture {
    fn sample(&self, uv: [f32; 2]) -> [f32; 4] {
        let size = [self.image.width as i32, self.image.height as i32];
        let p: [f32; 2] = std::array::from_fn(|k| {
            // MIRRORONCE reflects negative coordinates, then clamps to the edge.
            let coordinate = if self.address[k] == 5 {
                uv[k].abs()
            } else {
                uv[k]
            };
            coordinate * size[k] as f32 - if self.linear { 0.5 } else { 0.0 }
        });
        let texel = |di: i32, dj: i32| {
            let mut ij = [
                (p[0].floor() as i32).saturating_add(di),
                (p[1].floor() as i32).saturating_add(dj),
            ];
            for k in 0..2 {
                let n = size[k];
                ij[k] = match self.address[k] {
                    1 => ij[k].rem_euclid(n),
                    2 => {
                        let t = ij[k].rem_euclid(2 * n);
                        if t < n { t } else { 2 * n - 1 - t }
                    }
                    4 if !(0..n).contains(&ij[k]) => return self.border,
                    _ => ij[k].clamp(0, n - 1),
                };
            }
            let off = (ij[1] as usize * size[0] as usize + ij[0] as usize) * 4;
            std::array::from_fn(|k| f32::from(self.image.rgba[off + k]) / 255.0)
        };
        let a = texel(0, 0);
        if !self.linear {
            return a;
        }
        let (b, c, d) = (texel(1, 0), texel(0, 1), texel(1, 1));
        let (u, v) = (p[0] - p[0].floor(), p[1] - p[1].floor());
        std::array::from_fn(|k| {
            (a[k] * (1.0 - u) + b[k] * u) * (1.0 - v) + (c[k] * (1.0 - u) + d[k] * u) * v
        })
    }
}

pub(super) struct Mask {
    stages: [Option<Texture>; 4],
    def: PixelShaderDef,
    options: PixelOptions,
    uniforms: interp::Uniforms,
}

impl Mask {
    fn covers(&self, uv: [f32; 2]) -> bool {
        let inputs = interp::Inputs {
            t: std::array::from_fn(|i| {
                let [sx, sy, ox, oy] = self.stages[i]
                    .as_ref()
                    .map_or([1., 1., 0., 0.], |s| s.transform);
                [uv[0] * sx + ox, uv[1] * sy + oy, 0.0, 1.0]
            }),
            d0: [1.; 4],
            front: true,
            ..Default::default()
        };
        interp::run(&self.def, &self.options, &inputs, &self.uniforms, self).is_some()
    }
}

impl interp::Sampler for Mask {
    fn sample(&self, stage: usize, _dim: TextureDim, coord: [f32; 3]) -> [f32; 4] {
        self.stages[stage]
            .as_ref()
            .expect("validated 2D sampler")
            .sample([coord[0], coord[1]])
    }
}

/// What a material whose silhouette could not be decoded casts, and the line
/// that says so. An opaque pass is solid (its cutout is unknown, its body is
/// not), so a ray never passes through ground or a wall for want of a
/// decoder; a transparent pass has no body to fall back to and casts nothing.
fn settle(
    error: &anyhow::Error,
    transparent: bool,
    name: &str,
    shader: TagId,
) -> (Coverage, String) {
    let (coverage, effect) = if transparent {
        (
            Coverage::Empty,
            "Its transparent triangles were excluded from visibility.",
        )
    } else {
        (
            Coverage::Solid,
            "Its opaque triangles are treated as solid.",
        )
    };
    (
        coverage,
        format!(
            "Caster material {name} ({:#010x}): {error:#}. {effect}",
            shader.0
        ),
    )
}

pub(super) struct Materials {
    pub coverage: Vec<Coverage>,
    pub warnings: Vec<String>,
    /// Live GI's reading (`Materials::for_gi`): a world water material
    /// casts and blocks nothing, and its triangles are kept apart in
    /// `water_tris` for the water senders (live-bounce.md, "Water").
    pub gi: bool,
    /// Per material: its template lives in a `water` folder.
    pub water: Vec<bool>,
    /// The water triangles of the section being read (GI only); the caller
    /// drains them with the section's cluster.
    pub water_tris: Vec<super::Triangle>,
    seen: HashMap<(TagId, bool, bool), usize>,
    images: HashMap<(TagId, u32), Arc<Level>>,
    library: ShaderLibrary,
    /// The device's default stage palette (`tags::lighting::scene_palette`),
    /// which a P8 or P8Bump cutout on stages 0..2 is expanded through.
    palette: Option<[u32; 256]>,
}

impl Materials {
    /// `palette` is the disc executable's scene palette; without it a
    /// palettised cutout cannot be read and its material casts as
    /// [`settle`] says.
    pub fn new<R: Read + Seek>(map: &mut Map<R>, palette: Option<&[u32; 256]>) -> Result<Self> {
        Ok(Self {
            coverage: Vec::new(),
            warnings: Vec::new(),
            gi: false,
            water: Vec::new(),
            water_tris: Vec::new(),
            seen: HashMap::new(),
            images: HashMap::new(),
            library: ShaderLibrary::read(map)?,
            palette: palette.copied(),
        })
    }

    /// The materials as live GI reads them: water takes no part in the
    /// trace (a ray passes it, so the bed under it is lit and seen through
    /// it) and is kept apart as senders.
    pub fn for_gi<R: Read + Seek>(map: &mut Map<R>, palette: Option<&[u32; 256]>) -> Result<Self> {
        Ok(Self { gi: true, ..Self::new(map, palette)? })
    }

    /// Whether `shader`'s template lives in a `water` folder.
    fn is_water<R: Read + Seek>(&self, map: &mut Map<R>, shader: TagId) -> bool {
        let Ok(instance) = self.library.shader(shader) else { return false };
        map.tag(instance.template.id)
            .ok()
            .and_then(|t| t.name.as_deref())
            .is_some_and(scenario_edit::scene::is_water_template)
    }

    /// The shader of each material index, as [`Self::index`] numbered them.
    pub fn shaders(&self) -> Vec<TagId> {
        let mut out = vec![TagId::NULL; self.coverage.len()];
        for (&(shader, _, _), &i) in &self.seen {
            out[i] = shader;
        }
        out
    }

    pub fn index<R: Read + Seek>(
        &mut self,
        map: &mut Map<R>,
        files: &mut ResourceFiles,
        shader: TagId,
        object: bool,
        transparent: bool,
    ) -> usize {
        let key = (shader, object, transparent);
        if let Some(&idx) = self.seen.get(&key) {
            return idx;
        }
        let coverage = match self.resolve(map, files, shader, object, transparent) {
            Ok(c) => c,
            Err(e) => {
                let name = map
                    .tag(shader)
                    .ok()
                    .and_then(|t| t.name.as_deref())
                    .unwrap_or("unnamed");
                let (coverage, warning) = settle(&e, transparent, name, shader);
                self.warnings.push(warning);
                coverage
            }
        };
        let water = !object && self.is_water(map, shader);
        let coverage = if water && self.gi { Coverage::Empty } else { coverage };
        let idx = self.coverage.len();
        self.coverage.push(coverage);
        self.water.push(water);
        self.seen.insert(key, idx);
        idx
    }

    fn resolve<R: Read + Seek>(
        &mut self,
        map: &mut Map<R>,
        files: &mut ResourceFiles,
        shader: TagId,
        object: bool,
        transparent: bool,
    ) -> Result<Coverage> {
        // Drawn unassigned BSP parts still have a geometric silhouette.
        if shader == TagId::NULL {
            return Ok(if transparent {
                Coverage::Empty
            } else {
                Coverage::Solid
            });
        }
        let instance = self.library.shader(shader)?;
        let template = self.library.template(instance.template.id)?.compiled()?;
        template.validate()?;
        let first_lod = |layer| {
            (0..template.lods.len()).find(|&lod| {
                template
                    .layer_passes(lod, layer)
                    .is_some_and(|passes| !passes.is_empty())
            })
        };
        let (layer, lod, implementation) = if let Some(lod) = first_lod(10) {
            (10, lod, if object { 1 } else { 2 })
        } else if transparent {
            return Ok(Coverage::Empty);
        } else if let Some(lod) = first_lod(1) {
            // Missing optional shadow pass on a solid part: the base-depth
            // pass carries the material's cutout.
            (1, lod, 0)
        } else {
            return Ok(Coverage::Solid);
        };
        let selected = self.library.selected_implementation(
            shader,
            PassSelection {
                lod,
                layer,
                pass: 0,
                implementation,
            },
            None,
            None,
        )?;
        ensure!(
            selected.layer_passes == 1,
            "multiple depth passes in layer {layer}"
        );
        self.mask_for_pass(map, files, &selected.implementation)
    }

    fn mask_for_pass<R: Read + Seek>(
        &mut self,
        map: &mut Map<R>,
        files: &mut ResourceFiles,
        imp: &tags_material::ResolvedImplementation,
    ) -> Result<Coverage> {
        let mut state = RenderState::default();
        let table = RenderStateTable::for_build(HALO2_BUILD);
        for s in &imp.render_states {
            state
                .set_guest(&table, u32::from(s.state), s.value)
                .map_err(|e| anyhow::anyhow!("render state {e:?}"))?;
        }
        let alpha_test = (state.alpha_test_enable && state.alpha_func != CompareFunc::Always)
            .then_some(match state.alpha_func {
                CompareFunc::Always => AlphaFunc::Always,
                CompareFunc::Never => AlphaFunc::Never,
                CompareFunc::Greater => AlphaFunc::Greater,
                CompareFunc::GreaterEqual => AlphaFunc::GreaterEqual,
                CompareFunc::Equal => AlphaFunc::Equal,
                CompareFunc::NotEqual => AlphaFunc::NotEqual,
                CompareFunc::Less => AlphaFunc::Less,
                CompareFunc::LessEqual => AlphaFunc::LessEqual,
            });
        let alpha_kill =
            std::array::from_fn(|i| imp.stage_states.get(i).is_some_and(|s| s.alpha_kill != 0));
        if alpha_test.is_none() && !alpha_kill.contains(&true) {
            return Ok(Coverage::Solid);
        }
        if alpha_test == Some(AlphaFunc::Never) {
            return Ok(Coverage::Empty);
        }
        let options = PixelOptions {
            alpha_test,
            alpha_kill,
            ..Default::default()
        };
        let def = PixelShaderDef::from_bytes(&imp.pixel_shader)?
            .with_default_final_combiner(false, false);
        // ShaderLibrary resolves material and engine constants into this
        // definition, as native_render::program::translate_pass reads them.
        let (c0, c1) = def.embedded_constants();
        let uniforms = interp::Uniforms {
            c0,
            c1,
            alpha_ref: [f32::from(state.alpha_ref); 4],
            ..Default::default()
        };
        let mut stages = std::array::from_fn(|_| None);
        for (i, mode) in def.decode().texture_modes.iter().enumerate() {
            match mode {
                TexMode::None | TexMode::Passthru => continue,
                TexMode::Project2d => (),
                _ => bail!("alpha-test stage {i} has unsupported mode {mode:?}"),
            }
            let binding = imp.textures[i].context("unbound alpha-test texture")?;
            let TextureSource::Bitmap { bitmap, image, .. } = binding.source else {
                bail!("alpha-test stage {i} requires {:?}", binding.source);
            };
            let key = (bitmap, image);
            let level = if let Some(cached) = self.images.get(&key) {
                cached.clone()
            } else {
                let tags::TagData::Bitmap(b) = tags::DecodedTag::read(map, bitmap)?.data else {
                    bail!("alpha-test texture isn't a bitmap");
                };
                let frame = b
                    .images
                    .get(image as usize)
                    .context("alpha-test frame outside bitmap")?;
                ensure!(
                    frame.kind == tags::TextureKind::D2,
                    "alpha-test frame is not a 2D image"
                );
                let level = assets::decode_image(frame, files)?
                    .levels
                    .into_iter()
                    .find(|l| l.face == 0 && l.level == 0 && l.depth == 1)
                    .context("no 2D bitmap level")?;
                let level = Arc::new(through_palette(level, frame.format, i, self.palette.as_ref())?);
                self.images.insert(key, level.clone());
                level
            };
            let mut transform = [1., 1., 0., 0.];
            if let Some(r) = imp
                .vertex_constants
                .iter()
                .find(|r| r.index as usize == 18 + i)
            {
                for (k, x) in transform.iter_mut().enumerate() {
                    if r.written & (1 << k) != 0 {
                        *x = r.value[k];
                    }
                }
            }
            let s = imp
                .stage_states
                .get(i)
                .context("missing alpha-test sampler state")?;
            ensure!(s.color_sign == 0, "signed alpha-test sampler");
            ensure!(
                [s.address_u, s.address_v]
                    .iter()
                    .all(|a| (1..=5).contains(a)),
                "unknown alpha-test addressing"
            );
            stages[i] = Some(Texture {
                image: level,
                transform,
                linear: s.mag_filter != 1,
                address: [s.address_u, s.address_v],
                border: shaders::psh::argb(s.border_color),
            });
        }
        Ok(Coverage::Mask(Box::new(Mask {
            stages,
            def,
            options,
            uniforms,
        })))
    }
}

/// A decoded stage level as stage `stage` samples it. The tag carries no
/// palette, and `assets` decodes a P8 or P8Bump image as its index in every
/// channel; the device expands it through the palette bound at its stage,
/// which on stages 0..2 is the scene palette (the bump maps' normals, and
/// in their alpha the cutout an alpha-tested pass kills by;
/// native-world-materials.md, "Palettised stage bitmaps"). Stage 3 holds a
/// lightmap's palette in the structure's draw and is refused, as the
/// renderer refuses it.
fn through_palette(
    mut level: Level,
    format: tags::PixelFormat,
    stage: usize,
    palette: Option<&[u32; 256]>,
) -> Result<Level> {
    if !matches!(format, tags::PixelFormat::P8 | tags::PixelFormat::P8Bump) {
        return Ok(level);
    }
    ensure!(
        stage < 3,
        "alpha-test texture is {format:?} on stage {stage}, which holds no scene palette"
    );
    let palette = palette.with_context(|| {
        format!("alpha-test texture is {format:?} and the disc executable's scene palette was not read")
    })?;
    for texel in level.rgba.chunks_exact_mut(4) {
        let index = texel[0];
        texel.copy_from_slice(&tags::lighting::palette_rgba(palette, index));
    }
    Ok(level)
}

/// The coarsest and finest mask grids, cells a UV unit each way.
const GRID_MIN: u32 = 32;
const GRID_MAX: u32 = 256;

impl Mask {
    /// The grid the tracer's mask samples this cutout on, a UV unit each
    /// way (`light_bake::mask::Coverage::sample`): a texel of its widest
    /// stage's image a cell, over the repeats its transform puts in a unit,
    /// held between [`GRID_MIN`] and [`GRID_MAX`].
    fn grid(&self) -> [u32; 2] {
        let mut g = [GRID_MIN; 2];
        for s in self.stages.iter().flatten() {
            let size = [s.image.width, s.image.height];
            for k in 0..2 {
                let cells = size[k] as f32 * s.transform[k].abs();
                if cells.is_finite() {
                    g[k] = g[k].max(cells.ceil() as u32);
                }
            }
        }
        g.map(|c| c.clamp(GRID_MIN, GRID_MAX))
    }
}

impl Coverage {
    /// The grid its mask is sampled on ([`Mask::grid`]); a solid or empty
    /// material's is the coarsest, which it does not read.
    pub fn grid(&self) -> [u32; 2] {
        match self {
            Self::Mask(m) => m.grid(),
            _ => [GRID_MIN; 2],
        }
    }
}

#[cfg(test)]
pub(super) fn invented_cutout() -> Coverage {
    // A two-texel 2D texture, alpha kill on stage zero.
    let def = PixelShaderDef {
        texture_modes: 1,
        ..Default::default()
    };
    let options = PixelOptions {
        alpha_kill: [true, false, false, false],
        ..Default::default()
    };
    let image = Arc::new(Level {
        face: 0,
        level: 0,
        width: 2,
        height: 1,
        depth: 1,
        rgba: vec![255, 255, 255, 0, 255, 255, 255, 255],
    });
    let mut stages = std::array::from_fn(|_| None);
    stages[0] = Some(Texture {
        image,
        address: [1, 1],
        border: [0.; 4],
        linear: false,
        transform: [1., 1., 0., 0.],
    });
    Coverage::Mask(Box::new(Mask {
        stages,
        def,
        options,
        uniforms: Default::default(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undecodable_opaque_material_is_solid_and_named() {
        let e = anyhow::anyhow!("alpha-test texture is P8, whose palette alpha is runtime device state");
        let (c, w) = settle(&e, false, "levels/a/ground_sandwet", TagId(0x1234));
        assert!(matches!(c, Coverage::Solid));
        assert!(c.covers([0.5, 0.5]));
        assert!(w.contains("ground_sandwet") && w.contains("P8"), "{w}");
    }

    /// A 2 by 1 P8Bump level as `assets` decodes it: the index in every
    /// channel.
    fn indexed(indices: [u8; 2]) -> Level {
        Level {
            face: 0,
            level: 0,
            width: 2,
            height: 1,
            depth: 1,
            rgba: indices.iter().flat_map(|&i| [i, i, i, 255]).collect(),
        }
    }

    #[test]
    fn a_palettised_cutout_takes_its_alpha_from_the_scene_palette() {
        // Tree leaves: an alpha-tested pass kills by its P8Bump bump map's
        // alpha, which is the scene palette entry's, not the index.
        let mut palette = [0xff80_80ffu32; 256];
        palette[7] = 0x0080_80ff;
        let level = through_palette(indexed([7, 9]), tags::PixelFormat::P8Bump, 0, Some(&palette)).unwrap();
        assert_eq!(level.rgba, [0x80, 0x80, 0xff, 0x00, 0x80, 0x80, 0xff, 0xff]);
        // Another format keeps its texels.
        let argb = through_palette(indexed([7, 9]), tags::PixelFormat::Argb8888, 0, None).unwrap();
        assert_eq!(argb.rgba, indexed([7, 9]).rgba);
    }

    #[test]
    fn a_palettised_cutout_without_its_palette_is_named() {
        let p = [0u32; 256];
        let e = through_palette(indexed([0, 0]), tags::PixelFormat::P8Bump, 1, None).unwrap_err();
        assert!(format!("{e:#}").contains("scene palette"), "{e:#}");
        // Stage 3 holds a lightmap's palette, not the scene's.
        assert!(through_palette(indexed([0, 0]), tags::PixelFormat::P8, 3, Some(&p)).is_err());
    }

    #[test]
    fn a_masks_grid_is_its_images_texels_over_its_repeats() {
        // A 2 by 1 image once a UV unit: under the coarsest grid.
        assert_eq!(invented_cutout().grid(), [GRID_MIN; 2]);
        // 128 by 64, three repeats across: past the finest grid; one down.
        let Coverage::Mask(mut m) = invented_cutout() else { unreachable!() };
        let s = m.stages[0].as_mut().unwrap();
        s.image = Arc::new(Level { width: 128, height: 64, rgba: vec![0; 128 * 64 * 4], ..indexed([0, 0]) });
        s.transform = [3.0, -1.0, 0.0, 0.0];
        assert_eq!(m.grid(), [GRID_MAX, 64]);
        assert_eq!(Coverage::Solid.grid(), [GRID_MIN; 2]);
    }

    #[test]
    fn undecodable_transparent_material_casts_nothing() {
        let e = anyhow::anyhow!("alpha-test texture is P8Bump");
        let (c, _) = settle(&e, true, "glass", TagId(1));
        assert!(matches!(c, Coverage::Empty));
    }
}
