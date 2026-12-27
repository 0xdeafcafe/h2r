//! A model (`mode`, `hlmt`, or an object naming one) as glTF 2.0 (`.glb`),
//! with OBJ beside it when asked. The render model is read as the Model
//! tab reads it ([`model_view::resolve_in`], `RenderModelGeometry`), cut into
//! drawn pieces and written by Live's glb writer
//! (`cmd_live::live_models::{pieces, pose_mesh, write_glb}`), so a glb
//! here is built as Live's models are.
//!
//! | Option            | What it writes                                            |
//! |-------------------|-----------------------------------------------------------|
//! | variants          | a set per `hlmt` variant (all, or those named)            |
//! | variant files     | one glb with a node per set, or a glb per set             |
//! | regions           | only the regions named                                    |
//! | permutations      | per region the first named it has; `[]`: a set per one    |
//! | LODs              | the finest, or a set per distinct level (`<set>/lod<k>`)  |
//! | materials         | PBR looks with embedded PNGs, the PNGs under `.textures/`,|
//! |                   | each shader's fields in `<stem>.materials.json`           |
//! | skeleton          | the nodes as joints, vertices skinned (JOINTS/WEIGHTS)    |
//! | markers           | an empty per marker (`marker_<name>`), under its joint    |
//! | animations        | the graph's clips (named, or all) as glTF animations      |
//! | collision/physics | `<stem>.collision.glb`/`.physics.glb` (+ `.obj`)          |
//! | up, units         | Y or Z up; metres or world units                          |
//!
//! A set draws per region the permutation the variant gives (its likeliest
//! the render model has), else the region's first, as the game and the
//! Model tab do.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use cmd_live::live_models::{
    self as live, Bone, Clip, IDENTITY, Joint, Marker, Material, Model, Part, Primitive, Skeleton, Source,
};
use map::TagId;
use serde_json::{Value, json};
use tags::anim_sample::{Mat4, Pose, mat_mul};
use tags::model::RenderModelGeometry;
use tags::object::Context;

use super::{Item, Options, Out, Up, VariantFiles, file_safe, with_suffix};
use crate::app::App;
use crate::app::anim::player::Chain;
use crate::app::model_view::{self, Target, Variant};

pub(crate) mod pieces;

/// Frames a second the game's animations run at.
const FPS: f32 = 30.0;

/// What a model is read into.
struct Read {
    target: Target,
    geo: RenderModelGeometry,
    bones: Vec<Bone>,
    markers: Vec<Marker>,
    variants: Vec<Variant>,
    collision: Option<TagId>,
    physics: Option<TagId>,
}

impl Read {
    fn new(app: &App, tag: TagId) -> Result<Self, String> {
        let mut map = app.open_shown_map()?;
        let mut files = app.shown_raw_files()?;
        let ctx = Context::read(&mut map).map_err(|e| format!("the map's tags: {e}"))?;
        // A copy a package adds is not in the map: it has the shape of the
        // model it names.
        let doc = app.shown_tags();
        let target = model_view::resolve_in(doc, &ctx, tag)?;
        let geo = RenderModelGeometry::read(&mut map, target.mode, &mut live::Res(&mut files))
            .map_err(|e| format!("the render model: {e}"))?;
        let bones = geo
            .nodes
            .iter()
            .map(|n| Bone {
                name: n.name.clone().unwrap_or_default(),
                parent: usize::try_from(n.wire.parent_index).ok(),
                translation: n.wire.translation,
                rotation: n.wire.orientation,
            })
            .collect();
        let markers = scenario_edit::native_view::preview::markers(&ctx, target.mode)
            .unwrap_or_default()
            .into_iter()
            .map(|m| Marker { name: m.name, node: m.node, translation: m.translation, rotation: m.rotation })
            .collect();
        let (variants, collision, physics) = match target.hlmt {
            Some(hlmt) => {
                let variants = match doc.tag(hlmt) {
                    Some(_) => model_view::read_variants(doc, hlmt)?.0,
                    None => Vec::new(),
                };
                let r = ctx.resolve_model(doc.root_like(hlmt), tags::StringId(0)).map_err(|e| e.to_string())?;
                (variants, r.collision_model.map(|l| l.id), r.physics_model.map(|l| l.id))
            }
            None => (Vec::new(), None, None),
        };
        Ok(Self { target, geo, bones, markers, variants, collision, physics })
    }

    fn region_name(&self, i: usize) -> String {
        self.geo.regions[i].name.clone().unwrap_or_else(|| format!("region {i}"))
    }

    fn permutation_names(&self, i: usize) -> Vec<String> {
        self.geo.regions[i]
            .permutations
            .iter()
            .enumerate()
            .map(|(k, p)| p.name.clone().unwrap_or_else(|| format!("permutation {k}")))
            .collect()
    }
}

/// One mesh written: a variant, a permutation or a level of one; its
/// `(region, permutation)` picks and the level (`None`: the finest).
struct Set {
    name: String,
    picks: Vec<(usize, usize)>,
    lod: Option<usize>,
}

/// The sets `o` asks for, and what it named that the model lacks.
fn sets(r: &Read, o: &Options) -> (Vec<Set>, Vec<String>) {
    let mut notes = Vec::new();
    let regions: Vec<usize> = (0..r.geo.regions.len())
        .filter(|&i| o.regions.as_ref().is_none_or(|keep| keep.contains(&r.region_name(i))))
        .collect();
    if let Some(keep) = &o.regions {
        for name in keep {
            if !(0..r.geo.regions.len()).any(|i| r.region_name(i) == *name) {
                notes.push(format!("the model has no region {name:?}"));
            }
        }
    }
    let mut base = Vec::new();
    if o.permutations.as_ref().is_some_and(Vec::is_empty) {
        // Every permutation, a set each.
        for &i in &regions {
            for (k, p) in r.permutation_names(i).into_iter().enumerate() {
                base.push(Set { name: format!("{}/{p}", r.region_name(i)), picks: vec![(i, k)], lod: None });
            }
        }
    } else {
        let wanted: Vec<&Variant> = match &o.variants {
            None => r.variants.iter().collect(),
            Some(names) => {
                for n in names {
                    if !r.variants.iter().any(|v| v.name == *n) {
                        notes.push(format!("the model has no variant {n:?}"));
                    }
                }
                r.variants.iter().filter(|v| names.contains(&v.name)).collect()
            }
        };
        let pick = |variant: Option<&Variant>| -> Vec<(usize, usize)> {
            regions
                .iter()
                .filter_map(|&i| {
                    let perms = r.permutation_names(i);
                    let named = o
                        .permutations
                        .iter()
                        .flatten()
                        .find_map(|want| perms.iter().position(|p| p == want));
                    let from_variant = variant
                        .and_then(|v| v.likeliest(&r.region_name(i), &perms))
                        .and_then(|name| perms.iter().position(|p| p == name));
                    let k = named.or(from_variant).or((!perms.is_empty()).then_some(0))?;
                    Some((i, k))
                })
                .collect()
        };
        if wanted.is_empty() && (r.variants.is_empty() || o.variants.is_none()) {
            base.push(Set { name: "default".into(), picks: pick(None), lod: None });
        }
        for v in wanted {
            base.push(Set { name: v.name.clone(), picks: pick(Some(v)), lod: None });
        }
    }
    if !o.all_lods {
        return (base, notes);
    }
    // A set per distinct level, finest first.
    let mut out = Vec::new();
    for set in base {
        let mut seen: Vec<Vec<usize>> = Vec::new();
        let mut levels = Vec::new();
        for lod in (0..6).rev() {
            let sections = sections_of(r, &set.picks, Some(lod));
            if sections.is_empty() || seen.contains(&sections) {
                continue;
            }
            seen.push(sections);
            levels.push(lod);
        }
        if levels.len() <= 1 {
            out.push(set);
            continue;
        }
        for lod in levels {
            out.push(Set { name: format!("{}/lod{lod}", set.name), picks: set.picks.clone(), lod: Some(lod) });
        }
    }
    (out, notes)
}

/// The sections a set draws: each pick's at `lod` (else the nearest
/// coarser one it has), or its finest.
fn sections_of(r: &Read, picks: &[(usize, usize)], lod: Option<usize>) -> Vec<usize> {
    let mut out = Vec::new();
    for &(i, k) in picks {
        let Some(p) = r.geo.regions.get(i).and_then(|reg| reg.permutations.get(k)) else { continue };
        let s = match lod {
            Some(l) => p.lod_sections[..=l].iter().rev().flatten().next().copied(),
            None => p.best_section(),
        };
        if let Some(s) = s
            && !out.contains(&s)
        {
            out.push(s);
        }
    }
    out
}

/// The tag's last path component: the mesh's label.
fn stem_name(name: &str) -> &str {
    name.rsplit(['\\', '/']).next().unwrap_or(name)
}

/// What `item` writes: the glbs (and OBJs) by set, the materials JSON,
/// the collision and physics meshes.
fn files(r: &Read, base: &Path, o: &Options, sets: &[Set]) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let per_set = o.variant_files == VariantFiles::Separate && sets.len() > 1;
    if per_set {
        for s in sets {
            let stem = with_suffix(base, &format!(".{}", file_safe(&s.name.replace('/', "."))));
            files.push(with_suffix(&stem, ".glb"));
            if o.obj {
                files.push(with_suffix(&stem, ".obj"));
            }
        }
    } else {
        files.push(with_suffix(base, ".glb"));
        if o.obj {
            files.push(with_suffix(base, ".obj"));
        }
    }
    if o.obj {
        files.push(with_suffix(base, ".mtl"));
    }
    if o.materials {
        files.push(with_suffix(base, ".materials.json"));
    }
    for (on, id, ext) in [(o.collision, r.collision, "collision"), (o.physics, r.physics, "physics")] {
        if on && id.is_some() {
            files.push(with_suffix(base, &format!(".{ext}.glb")));
            if o.obj {
                files.push(with_suffix(base, &format!(".{ext}.obj")));
            }
        }
    }
    files
}

pub(super) fn plan(app: &mut App, item: &Item, base: &Path, o: &Options) -> Result<(Vec<PathBuf>, Vec<String>), String> {
    let r = Read::new(app, item.tag)?;
    let (sets, mut notes) = sets(&r, o);
    if sets.is_empty() {
        return Err("no region or permutation is left to write".into());
    }
    if o.materials {
        notes.push(format!("textures: a PNG per decoded material map under {}", textures_dir(base).display()));
    }
    for (on, id, what) in [(o.collision, r.collision, "collision"), (o.physics, r.physics, "physics")] {
        if on && id.is_none() {
            notes.push(format!("the model has no {what} model"));
        }
    }
    Ok((files(&r, base, o, &sets), notes))
}

fn textures_dir(base: &Path) -> PathBuf {
    with_suffix(base, ".textures")
}

pub(super) fn write(app: &mut App, item: &Item, base: &Path, o: &Options) -> Result<Vec<Out>, String> {
    let r = Read::new(app, item.tag)?;
    let (sets, notes) = sets(&r, o);
    if sets.is_empty() {
        return Err("no region or permutation is left to write".into());
    }
    let mut out: Vec<Out> = notes.into_iter().map(Out::Note).collect();
    let (materials, shader_rows) = materials(app, &r, o, &mut out)?;
    let skeleton = if o.skeleton { skeleton(app, &r, o, &mut out) } else { None };
    let rest = live::rest_world(&r.bones);
    // Each set's mesh, model space at rest.
    let meshes: Vec<(String, Vec<Primitive>)> = sets
        .iter()
        .map(|s| {
            let skip = vec![false; r.geo.materials.len()];
            let src = Source {
                bones: r.bones.clone(),
                markers: Vec::new(),
                pieces: live::pieces(&r.geo, &sections_of(&r, &s.picks, s.lod), &skip),
                materials: Vec::new(),
                change_colour: Vec::new(),
            };
            let mut prims = live::pose_mesh(&src, &rest);
            if skeleton.is_none() {
                for p in &mut prims {
                    p.joints.clear();
                    p.weights.clear();
                }
            }
            (s.name.clone(), prims)
        })
        .collect();
    if meshes.iter().all(|(_, p)| p.is_empty()) {
        return Err("the model has no drawn triangles".into());
    }
    let mut nodes = Vec::new();
    let mut attach = BTreeMap::new();
    if o.markers {
        let mut seen: BTreeMap<String, usize> = BTreeMap::new();
        for m in &r.markers {
            let Some(at) = rest.get(m.node) else { continue };
            let n = seen.entry(m.name.clone()).or_default();
            let name = if *n == 0 { format!("marker_{}", m.name) } else { format!("marker_{}_{n}", m.name) };
            *n += 1;
            nodes.push((name.clone(), live::marker_world(at, m)));
            if skeleton.is_some() {
                attach.insert(name, m.node);
            }
        }
    }
    let label = stem_name(&item.name).to_owned();
    let model_of = |primitives: Vec<Primitive>, parts: Vec<Part>, set: Option<&str>| {
        let mut extras = serde_json::Map::new();
        extras.insert("tag".into(), json!(item.id));
        extras.insert("render_model".into(), json!(app.shown_tags().tag(r.target.mode).map(|t| t.name.clone())));
        extras.insert("up".into(), json!(match o.up { Up::Y => "y", Up::Z => "z" }));
        extras.insert("scale".into(), json!(o.scale()));
        if let Some(s) = set {
            extras.insert("set".into(), json!(s));
        }
        let mut skeleton = skeleton.clone();
        if let Some(sk) = &mut skeleton {
            sk.attach = attach.clone();
        }
        let mut m = Model {
            mesh_name: label.clone(),
            primitives,
            materials: materials.clone(),
            nodes: nodes.clone(),
            extras,
            skeleton,
            parts,
            ..Model::default()
        };
        reframe(&mut m, o);
        m
    };
    let per_set = o.variant_files == VariantFiles::Separate && meshes.len() > 1;
    let mut objs = Vec::new();
    if per_set {
        for (name, prims) in &meshes {
            let stem = with_suffix(base, &format!(".{}", file_safe(&name.replace('/', "."))));
            let m = model_of(prims.clone(), Vec::new(), Some(name));
            out.push(Out::File(with_suffix(&stem, ".glb"), live::write_glb(&m)));
            if o.obj {
                objs.push((with_suffix(&stem, ".obj"), vec![(name.clone(), prims.clone())]));
            }
        }
    } else {
        let m = if meshes.len() == 1 {
            model_of(meshes[0].1.clone(), Vec::new(), Some(&meshes[0].0))
        } else {
            let parts = meshes
                .iter()
                .map(|(name, prims)| Part { name: name.clone(), parent: None, local: IDENTITY, primitives: prims.clone(), ..Part::default() })
                .collect();
            model_of(Vec::new(), parts, None)
        };
        out.push(Out::File(with_suffix(base, ".glb"), live::write_glb(&m)));
        if o.obj {
            objs.push((with_suffix(base, ".obj"), meshes.clone()));
        }
    }
    if o.obj {
        let mtl = with_suffix(base, ".mtl");
        let mtl_name = file_name(&mtl);
        for (path, groups) in objs {
            out.push(Out::File(path, obj(&groups, &materials, Some(&mtl_name), o).into_bytes()));
        }
        out.push(Out::File(mtl.clone(), mtl_text(&materials, base, o).into_bytes()));
    }
    if o.materials {
        for (i, m) in materials.iter().enumerate() {
            for (suffix, image) in textures(m) {
                let png = bitmap_edit::encode_png(image.width, image.height, &image.rgba).map_err(|e| e.to_string())?;
                out.push(Out::File(textures_dir(base).join(texture_file(i, m, suffix)), png));
            }
        }
        let text = serde_json::to_vec_pretty(&json!({ "tag": item.id, "materials": shader_rows })).map_err(|e| e.to_string())?;
        out.push(Out::File(with_suffix(base, ".materials.json"), text));
    }
    collision_files(app, &r, base, o, &mut out);
    Ok(out)
}

pub(super) fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// A material's pictures written as PNGs, by file suffix.
fn textures(m: &Material) -> Vec<(&'static str, &live::Image)> {
    [("", &m.texture), ("_emissive", &m.emissive), ("_specular", &m.specular), ("_change_colour", &m.change_colour)]
        .into_iter()
        .filter_map(|(s, i)| Some((s, i.as_ref()?)))
        .collect()
}

fn texture_file(i: usize, m: &Material, suffix: &str) -> String {
    format!("{i:02}_{}{suffix}.png", file_safe(&m.name))
}

/// The model's materials: each shader's look (Live's
/// [`live::material_look_for`] over its decoded maps), or its name alone
/// when materials are off; and each shader's tag fields for the JSON.
fn materials(app: &App, r: &Read, o: &Options, out: &mut Vec<Out>) -> Result<(Vec<Material>, Vec<Value>), String> {
    let mut map = app.open_shown_map()?;
    let mut files = app.shown_raw_files()?;
    let mut materials = Vec::new();
    let mut rows = Vec::new();
    for (i, m) in r.geo.materials.iter().enumerate() {
        let shader = m.shader.id;
        let path = app.shown_tags().tag(shader).map(|t| t.name.clone());
        let name = path.as_deref().map_or_else(|| format!("material{i}"), |n| stem_name(n).to_owned());
        if !o.materials {
            materials.push(Material { name, ..Material::default() });
            continue;
        }
        let (template, bitmaps) = native_render::load::shader_bitmaps(&mut map, shader).unwrap_or_default();
        let base = native_render::load::base_map(&mut map, shader);
        let mut found = Vec::new();
        let mut names = Vec::new();
        for id in bitmaps {
            let Some(bname) = app.shown_tags().tag(id).map(|t| t.name.clone()) else { continue };
            names.push(bname.clone());
            let role = match (base, live::bitmap_role(&bname)) {
                (Some(b), _) if b == id => live::BitmapRole::Diffuse,
                (Some(_), live::BitmapRole::Diffuse) => live::BitmapRole::Other,
                (_, role) => role,
            };
            let wanted = role != live::BitmapRole::Other && !found.iter().any(|(r, i): &(live::BitmapRole, Option<live::Image>)| i.is_some() && *r == role);
            let image = if wanted {
                match crate::app::flat_picture::bitmap_picture(&mut map, &mut files, id, 0) {
                    Ok(p) => Some(live::Image { width: p.width, height: p.height, rgba: p.rgba }),
                    Err(e) => {
                        out.push(Out::Note(format!("{name}: {bname}: {e}")));
                        None
                    }
                }
            } else {
                None
            };
            found.push((role, image));
        }
        let (mut look, cc) = live::material_look_for(live::Surfaces::Object, &name, &template, found);
        if look.change_colour.is_none() {
            look.change_colour = cc;
        }
        let fields = crate::app::tag_api::read_tag(app.shown_tags(), shader).map(|v| v["fields"].clone()).unwrap_or(Value::Null);
        rows.push(json!({
            "index": i, "name": name, "shader": path, "template": template, "bitmaps": names,
            "textures": textures(&look).iter().map(|(s, _)| texture_file(i, &look, s)).collect::<Vec<_>>(),
            "fields": fields,
        }));
        materials.push(look);
    }
    Ok((materials, rows))
}

/// The render model's nodes as joints at rest, and the clips `o` asks for
/// sampled from the model's graph (and those it inherits) a frame at a
/// time, as the Model tab plays them.
fn skeleton(app: &App, r: &Read, o: &Options, out: &mut Vec<Out>) -> Option<Skeleton> {
    if r.bones.is_empty() {
        return None;
    }
    let empty = Pose { nodes: Vec::new() };
    let locals = live::posed_locals(&r.bones, &[], &empty);
    let joints = r
        .bones
        .iter()
        .zip(&locals)
        .enumerate()
        .map(|(j, (b, l))| Joint { name: b.name.clone(), parent: b.parent.filter(|&p| p < j), local: live::rigid(l) })
        .collect();
    let mut sk = Skeleton { joints, attach: BTreeMap::new(), clips: Vec::new() };
    let Some(wanted) = &o.animations else { return Some(sk) };
    let Some(graph) = r.target.graph else {
        out.push(Out::Note("the model names no animation graph".into()));
        return Some(sk);
    };
    let mut chain = match Chain::read(app, graph) {
        Ok(c) => c,
        Err(e) => {
            out.push(Out::Note(format!("animations: {e}")));
            return Some(sk);
        }
    };
    let mut files = match app.shown_raw_files() {
        Ok(f) => f,
        Err(e) => {
            out.push(Out::Note(format!("animations: {e}")));
            return Some(sk);
        }
    };
    for name in wanted {
        if chain.find(name).is_none() {
            out.push(Out::Note(format!("the graph has no animation {name:?}")));
        }
    }
    let names: Vec<String> = r.bones.iter().map(|b| b.name.clone()).collect();
    let model_names: Vec<Option<String>> = r.geo.nodes.iter().map(|n| n.name.clone()).collect();
    let base: Vec<([f32; 3], [f32; 4])> = r.bones.iter().map(|b| (b.translation, b.rotation)).collect();
    let entries: Vec<(usize, String, usize, bool)> = chain
        .animations
        .iter()
        .enumerate()
        .filter(|(_, a)| wanted.is_empty() || wanted.contains(&a.name))
        .map(|(i, a)| (i, a.name.clone(), a.frames, a.kind == "overlay"))
        .collect();
    for (entry, name, frames, overlay) in entries {
        let mut poses = Vec::new();
        for f in 0..frames.max(1) {
            match chain.sample(app, &mut files, entry, f as f32, &model_names) {
                Ok(p) => poses.push(p),
                Err(e) => {
                    out.push(Out::Note(format!("{name}: {e}")));
                    poses.clear();
                    break;
                }
            }
        }
        let Some(first) = poses.first().cloned() else { continue };
        let frames = poses
            .iter()
            .map(|p| live::clip_locals(&r.bones, &names, p, &base, overlay.then_some(&first)))
            .collect();
        sk.clips.push(Clip { name, fps: FPS, frames });
    }
    Some(sk)
}

/// `(x, y, z)` of the game's frame as the frame handed to the glb writer,
/// which turns Z up into Y up itself: unchanged for Y up, and the writer's
/// turn undone for Z up.
fn pre_axes(up: Up, v: [f32; 3]) -> [f32; 3] {
    match up {
        Up::Y => v,
        Up::Z => [v[0], -v[2], v[1]],
    }
}

/// The inverse of [`pre_axes`].
fn pre_axes_inv(up: Up, v: [f32; 3]) -> [f32; 3] {
    match up {
        Up::Y => v,
        Up::Z => [v[0], v[2], -v[1]],
    }
}

/// The change of frame `C` (axes and scale) and its inverse.
fn change(o: &Options) -> (Mat4, Mat4) {
    let s = o.scale();
    let col = |f: &dyn Fn([f32; 3]) -> [f32; 3], k: usize, by: f32| {
        let mut e = [0.0; 3];
        e[k] = 1.0;
        let v = f(e);
        [v[0] * by, v[1] * by, v[2] * by, 0.0]
    };
    let fwd = |v| pre_axes(o.up, v);
    let inv = |v| pre_axes_inv(o.up, v);
    let c = [col(&fwd, 0, s), col(&fwd, 1, s), col(&fwd, 2, s), [0.0, 0.0, 0.0, 1.0]];
    let ci = [col(&inv, 0, 1.0 / s), col(&inv, 1, 1.0 / s), col(&inv, 2, 1.0 / s), [0.0, 0.0, 0.0, 1.0]];
    (c, ci)
}

/// `model` moved into the written frame: points by `C`, directions by its
/// rotation, frames conjugated (`C F C^-1`, rigid again since `C` is a
/// rotation and a uniform scale).
pub(crate) fn reframe(model: &mut Model, o: &Options) {
    let (c, ci) = change(o);
    let s = o.scale();
    let frame = |m: &Mat4| mat_mul(&mat_mul(&c, m), &ci);
    let point = |p: [f32; 3]| {
        let v = pre_axes(o.up, p);
        [v[0] * s, v[1] * s, v[2] * s]
    };
    let prims = |ps: &mut Vec<Primitive>| {
        for p in ps {
            for v in &mut p.positions {
                *v = point(*v);
            }
            for n in &mut p.normals {
                *n = pre_axes(o.up, *n);
            }
        }
    };
    prims(&mut model.primitives);
    for part in &mut model.parts {
        prims(&mut part.primitives);
        part.local = frame(&part.local);
    }
    for (_, m) in &mut model.nodes {
        *m = frame(m);
    }
    if let Some(sk) = &mut model.skeleton {
        for j in &mut sk.joints {
            j.local = frame(&j.local);
        }
        for clip in &mut sk.clips {
            for f in &mut clip.frames {
                for m in f {
                    *m = frame(m);
                }
            }
        }
    }
}

/// Wavefront OBJ of `groups` (an `o` each, `usemtl` per primitive) in
/// the written frame; UVs flipped to OBJ's bottom-left origin.
pub(crate) fn obj(groups: &[(String, Vec<Primitive>)], materials: &[Material], mtl: Option<&str>, o: &Options) -> String {
    use std::fmt::Write as _;
    let mut s = String::from("# Studio Extract\n");
    if let Some(mtl) = mtl {
        s.push_str(&format!("mtllib {mtl}\n"));
    }
    let mut base = 1usize;
    for (name, prims) in groups {
        let _ = writeln!(s, "o {}", name.replace(' ', "_"));
        for p in prims {
            for v in &p.positions {
                let [x, y, z] = o.point(*v);
                let _ = writeln!(s, "v {x} {y} {z}");
            }
            for t in &p.uvs {
                let _ = writeln!(s, "vt {} {}", t[0], 1.0 - t[1]);
            }
            for n in &p.normals {
                let [x, y, z] = o.axes(*n);
                let _ = writeln!(s, "vn {x} {y} {z}");
            }
            if let Some(m) = materials.get(p.material) {
                let _ = writeln!(s, "usemtl {}", mtl_name(p.material, m));
            }
            let uv = p.uvs.len() == p.positions.len();
            let nrm = p.normals.len() == p.positions.len();
            for t in p.indices.chunks_exact(3) {
                let i = t.iter().map(|&i| base + i as usize);
                let face: Vec<String> = i
                    .map(|i| match (uv, nrm) {
                        (true, true) => format!("{i}/{i}/{i}"),
                        (true, false) => format!("{i}/{i}"),
                        (false, true) => format!("{i}//{i}"),
                        (false, false) => i.to_string(),
                    })
                    .collect();
                let _ = writeln!(s, "f {}", face.join(" "));
            }
            base += p.positions.len();
        }
    }
    s
}

fn mtl_name(i: usize, m: &Material) -> String {
    format!("{i:02}_{}", file_safe(&m.name))
}

pub(super) fn mtl_text(materials: &[Material], base: &Path, o: &Options) -> String {
    use std::fmt::Write as _;
    let dir = file_name(&textures_dir(base));
    let mut s = String::from("# Studio Extract\n");
    for (i, m) in materials.iter().enumerate() {
        let _ = writeln!(s, "newmtl {}", mtl_name(i, m));
        let _ = writeln!(s, "Kd 1 1 1");
        if o.materials && m.texture.is_some() {
            let _ = writeln!(s, "map_Kd {dir}/{}", texture_file(i, m, ""));
        }
        if o.materials && m.emissive.is_some() {
            let _ = writeln!(s, "map_Ke {dir}/{}", texture_file(i, m, "_emissive"));
        }
    }
    s
}

/// The collision and physics models as glbs (a part per OBJ object their
/// readers write) and, when asked, their OBJs, both in the written frame.
fn collision_files(app: &App, r: &Read, base: &Path, o: &Options, out: &mut Vec<Out>) {
    let mut map = match app.open_shown_map() {
        Ok(m) => m,
        Err(e) => {
            out.push(Out::Note(e));
            return;
        }
    };
    for (on, id, what) in [(o.collision, r.collision, "collision"), (o.physics, r.physics, "physics")] {
        if !on {
            continue;
        }
        let Some(id) = id else {
            out.push(Out::Note(format!("the model has no {what} model")));
            continue;
        };
        let text = if what == "collision" {
            tags::collision::Collision::read(&mut map, id).and_then(|c| c.to_obj())
        } else {
            tags::collision::PhysicsModel::read(&mut map, id).and_then(|p| p.to_obj())
        };
        let text = match text {
            Ok(t) => t,
            Err(e) => {
                out.push(Out::Note(format!("{what}: {e}")));
                continue;
            }
        };
        let groups = obj_groups(&text);
        let mut m = Model {
            mesh_name: what.into(),
            parts: groups
                .iter()
                .map(|(name, p)| Part { name: format!("{what}/{name}"), parent: None, local: IDENTITY, primitives: vec![p.clone()], ..Part::default() })
                .collect(),
            ..Model::default()
        };
        m.extras.insert("tag".into(), json!(app.shown_tags().tag(id).map(|t| t.name.clone())));
        reframe(&mut m, o);
        out.push(Out::File(with_suffix(base, &format!(".{what}.glb")), live::write_glb(&m)));
        if o.obj {
            out.push(Out::File(with_suffix(base, &format!(".{what}.obj")), obj(&groups.iter().map(|(n, p)| (n.clone(), vec![p.clone()])).collect::<Vec<_>>(), &[], None, o).into_bytes()));
        }
    }
}

/// An OBJ's objects (`o`) as primitives: positions and triangles (fans of
/// larger faces), indices local to each object.
pub(crate) fn obj_groups(text: &str) -> Vec<(String, Primitive)> {
    let mut all: Vec<[f32; 3]> = Vec::new();
    let mut groups: Vec<(String, Primitive, BTreeMap<usize, u32>)> = Vec::new();
    for line in text.lines() {
        let mut words = line.split_whitespace();
        match words.next() {
            Some("o") => groups.push((words.collect::<Vec<_>>().join(" "), Primitive::default(), BTreeMap::new())),
            Some("v") => {
                let v: Vec<f32> = words.filter_map(|w| w.parse().ok()).collect();
                if v.len() >= 3 {
                    all.push([v[0], v[1], v[2]]);
                }
            }
            Some("f") => {
                if groups.is_empty() {
                    groups.push(("mesh".into(), Primitive::default(), BTreeMap::new()));
                }
                let (_, prim, remap) = groups.last_mut().expect("a group");
                let ids: Vec<usize> = words
                    .filter_map(|w| w.split('/').next()?.parse::<usize>().ok())
                    .filter(|&i| i >= 1 && i <= all.len())
                    .collect();
                let mut local = |i: usize| -> u32 {
                    *remap.entry(i).or_insert_with(|| {
                        prim.positions.push(all[i - 1]);
                        (prim.positions.len() - 1) as u32
                    })
                };
                let ids: Vec<u32> = ids.into_iter().map(&mut local).collect();
                for k in 1..ids.len().saturating_sub(1) {
                    prim.indices.extend([ids[0], ids[k], ids[k + 1]]);
                }
            }
            _ => {}
        }
    }
    groups.into_iter().filter(|(_, p, _)| !p.indices.is_empty()).map(|(n, p, _)| (n, p)).collect()
}
