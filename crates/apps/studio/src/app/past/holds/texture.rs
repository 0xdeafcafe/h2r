//! Package texture comparisons use the same level twice, with the selected
//! package removed from the first load order.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::{Component, Path};
use std::sync::Arc;

use ::workspace::patches::Patch;
use ::workspace::{GameSet, Loaded, PackageRewrite, Target};
use assets::ResourceFiles;
use content::package::{Item, Manifest};
use content::patch;
use hostfs as fs;
use map::{FourCC, Map, ResourceFile, TagId, TagQuery};
use scenario_edit::MapSource;
use scenario_edit::geometry::Camera;
use scenario_edit::native_view::{preview, rest_nodes};
use tags::object::Metadata;
use tags::repo::TagKey;

use super::{Art, Sides, Thing, detail, says};
use crate::app::App;
use crate::app::changes_rows::RowKey;
use crate::app::package_journal::dir_of;
use crate::app::art_reads::Reads;
use crate::app::edited_map::{AnyMap, Built, MapBytes};
use crate::app::flat_picture;
use crate::app::package_doc;

const BITMAP: FourCC = FourCC(*b"bitm");
const MODE: FourCC = FourCC(*b"mode");
const NO_MODEL: &str = "No model in this level uses this image as a base colour";
const FILE: &str = "This picture is a new file without a model to show it on";
const NO_ORIGINAL: &str = "There is no original image";
const NO_LEVEL: &str = "Open a level that uses this texture to see it on a model";
const SIZE: [u32; 2] = [960, 540];

#[derive(Default)]
pub(super) struct Cache {
    selected: Option<(Key, Arc<GameSet>)>,
    generation: u64,
    reads: Reads<u64, Texture>,
    texture: Option<Arc<Texture>>,
}

// The frame that asked for a read is the only one that collects it.
impl Clone for Cache {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl fmt::Debug for Cache {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TextureComparison").finish_non_exhaustive()
    }
}

#[derive(PartialEq, Eq)]
struct Key {
    package: String,
    thing: String,
    lead: Option<RowKey>,
    holds: u64,
    world: u64,
}

pub(crate) struct Texture {
    pub flat: Sides,
    pub model: Result<Model, &'static str>,
    pub missing_before: &'static str,
    /// The saved source is shown when its applied image could not be read.
    pub source: bool,
}

impl Texture {
    fn fallback(flat: Sides, why: &'static str, missing_before: &'static str, source: bool) -> Self {
        Self { flat, model: Err(why), missing_before, source }
    }
}

pub(crate) struct Model {
    pub name: String,
    pieces: [preview::Piece; 2],
    nodes: Vec<preview::Matrix>,
    camera: Camera,
    sphere: ([f32; 3], f32),
}

impl Model {
    pub(crate) fn draw(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> [wgpu::Texture; 2] {
        self.pieces.each_ref().map(|piece| {
            let at = preview::Posed { piece, nodes: &self.nodes, sphere: self.sphere };
            preview::render_posed(device, queue, &[at], &self.camera, SIZE, preview::WELL_BACKGROUND, true)
        })
    }
}

/// A selected image, including a replacement's source for the flat fallback.
#[derive(Debug, PartialEq, Eq)]
struct Paint {
    tag: TagKey,
    image: usize,
    file: String,
    on: bool,
    new: bool,
}

impl Paint {
    fn patch(patch: &Patch) -> Option<Self> {
        let tag = patch.key().ok().filter(|tag| tag.group == BITMAP)?;
        if let Some(raw) = &patch.raw {
            return Some(Self { tag, image: raw.image.unwrap_or(0) as usize, file: raw.source.clone(), on: patch.on, new: false });
        }
        let new = patch.new.as_ref()?;
        Some(Self { tag, image: 0, file: new.source.clone(), on: patch.on, new: true })
    }

    fn item(item: &Item) -> Option<Self> {
        let file = item.source.clone()?;
        if let Some(tag) = ::workspace::painted_tag(item) {
            return Some(Self { tag, image: item.like? as usize, file, on: true, new: false });
        }
        let tag = ::workspace::added_tag(item).filter(|tag| tag.group == BITMAP)?;
        Some(Self { tag, image: 0, file, on: true, new: true })
    }
}

fn paint(lead: Option<&RowKey>, patches: &[Patch], manifest: Option<&Manifest>) -> Option<Paint> {
    match lead? {
        RowKey::Patch(id) => Paint::patch(patches.iter().find(|p| p.id == *id)?),
        RowKey::Item(file) => Paint::item(manifest?.items.iter().find(|i| i.source.as_ref() == Some(file))?),
    }
}

fn sides(before: Option<Art>, after: Option<Art>) -> Sides {
    if before.is_none() && after.is_none() {
        Sides::None
    } else {
        Sides::Pictures { before, after, pixels: true, moved: Vec::new() }
    }
}

fn source_art(dir: &Path, file: &str) -> Option<Art> {
    Path::new(file).components().all(|c| matches!(c, Component::Normal(_))).then_some(())?;
    detail::art(&fs::read(dir.join(file)).ok()?)
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The selected texture's flat pictures and model, once their reads
    /// finish. Both desktop and browser use the same package and model data.
    pub(crate) fn holds_texture(&mut self, thing: &Thing) -> Option<(u64, Arc<Texture>)> {
        let set = self.package_set();
        let key = Key {
            package: thing.package.clone(),
            thing: thing.id.clone(),
            lead: self.changes_page.lead().cloned(),
            holds: self.past.holds.rev(),
            world: self.session.world_rev(),
        };
        let mut cache = std::mem::take(&mut self.past.holds.texture);
        if cache.selected.as_ref().is_none_or(|(old, packages)| *old != key || !Arc::ptr_eq(packages, &set)) {
            cache.generation = cache.generation.wrapping_add(1);
            cache.texture = None;
            cache.selected = Some((key, Arc::clone(&set)));
        }
        let generation = cache.generation;
        if cache.texture.is_none() {
            let (key, _) = cache.selected.as_ref().unwrap();
            let root = self.data_root();
            let map = self.loaded_map().zip(self.session.source()).map(|(name, source)| (name.to_owned(), source.base()));
            let lead = key.lead.clone();
            let package = key.package.clone();
            let file = thing.file.is_some();
            let got = cache.reads.get(&generation, self.reads_from(), || {
                Ok(move || Ok(read_texture(&root, &package, lead.as_ref(), &set, map, file)))
            });
            if let Some(got) = got {
                let texture = got.unwrap_or_else(|_| Texture::fallback(Sides::None, "The model preview could not be prepared", "The original image could not be read", false));
                cache.texture = Some(Arc::new(texture));
            } else {
                crate::perf::keep_drawing("package texture comparison");
            }
        }
        let shown = cache.texture.clone().map(|texture| (generation, texture));
        self.past.holds.texture = cache;
        shown
    }
}

fn read_texture(
    root: &Path,
    package: &str,
    lead: Option<&RowKey>,
    set: &GameSet,
    map: Option<(String, MapSource)>,
    file: bool,
) -> Texture {
    let dir = dir_of(root, package).ok().flatten();
    let manifest = package_doc::manifest_of(root, package).ok();
    let patches = package_doc::read_patches(root, package).unwrap_or_default();
    let Some(paint) = paint(lead, &patches, manifest.as_ref()) else {
        let why = if file { FILE } else { "This change does not replace a texture image" };
        return Texture::fallback(Sides::None, why, NO_ORIGINAL, false);
    };
    let saved = dir.as_deref().and_then(|dir| source_art(dir, &paint.file));
    if paint.new {
        return Texture::fallback(sides(None, saved), FILE, NO_ORIGINAL, false);
    }
    let missing = "The original image could not be read";
    let Some((name, source)) = map else {
        return Texture::fallback(sides(None, saved), NO_LEVEL, "Open a level to see the original image", true);
    };
    if source.store_hash().is_some() {
        return Texture::fallback(
            sides(None, saved),
            "Open this level from the disc to see it with and without the package",
            "The original level is needed to read the original image",
            true,
        );
    }
    let mut after = set.loaded();
    // An off package can still be inspected. Keep the existing load order
    // and add the inspected package after the packages that are on.
    if !after.iter().any(|entry| entry.package.name() == package)
        && let Some(entry) = dir.as_deref().and_then(|dir| Loaded::from_dir(dir).ok())
    {
        after.push(entry);
    }
    let before = after.iter().filter(|entry| entry.package.name() != package).cloned().collect();
    let Ok((mut before_map, mut before_files, _)) = open(&name, &source, before, None) else {
        return Texture::fallback(sides(None, saved), "The level could not be read without this package", missing, true);
    };
    let (before_id, original) = image(&mut before_map, &mut before_files, &paint);
    let fallback = |why, original, saved| Texture::fallback(sides(original, saved), why, missing, true);
    if !paint.on {
        return fallback("This texture edit is turned off", original, saved);
    }
    let target = Target { name: &name, scope: ::workspace::scope_of(before_map.header().cache_type) };
    if !manifest.as_ref().is_some_and(|manifest| manifest.items.iter().any(|item| {
        item.source.as_deref() == Some(paint.file.as_str()) && target.takes(&item.maps)
    })) {
        return fallback("This texture edit does not apply to the open level", original, saved);
    }
    let Ok((mut after_map, mut after_files, applied)) = open(&name, &source, after, Some(package)) else {
        return fallback("The package could not be applied to this level", original, saved);
    };
    if !applied {
        return fallback("This texture edit does not apply to the open level", original, saved);
    }
    let (after_id, changed) = image(&mut after_map, &mut after_files, &paint);
    let (Some(before), Some(after)) = (before_id.filter(|_| original.is_some()), after_id.filter(|_| changed.is_some())) else {
        return fallback("The texture could not be read on both sides of this level", original, saved);
    };
    let model = model(
        (&mut before_map, &mut before_files, before),
        (&mut after_map, &mut after_files, after),
        &paint,
    );
    Texture { flat: sides(original, changed), model, missing_before: missing, source: false }
}

/// Use the package loader's actual on-disc rules, including map scope,
/// guards and load order. Each reader gets its own cursor in the map.
fn open(
    name: &str,
    source: &MapSource,
    packages: Vec<Loaded>,
    selected: Option<&str>,
) -> Result<(AnyMap, ResourceFiles, bool), String> {
    let local = || {
        let (reader, base, len) = source.reader_region().map_err(|why| why.to_string())?;
        MapBytes::new(Box::new(reader), Some((base, len)))
    };
    let mut rewrite = PackageRewrite::new(packages).strict(selected.into_iter().map(str::to_owned).collect());
    let rebuilt = rewrite.rebuild_streamed(name, &mut local()?)?;
    let applied = selected.is_some_and(|id| {
        let served = rewrite.served();
        let served = served.lock().unwrap_or_else(|e| e.into_inner());
        served.get(&name.to_ascii_lowercase()).is_some_and(|m| m.packages.iter().any(|p| p == id))
    });
    let mut files = ResourceFiles::new();
    for (selector, shared) in scenario_edit::geometry::shared_sources(source) {
        if let Ok((reader, base, len)) = shared.reader_region() {
            files.set_reader(selector, reader, base, len);
        }
    }
    let reader: Box<dyn crate::app::edited_map::ReadSeek> = if let Some(rebuilt) = rebuilt {
        let overlay = Arc::new(rebuilt.overlay);
        let len = overlay.len();
        let raw = Built { overlay: overlay.clone(), map: local()? };
        files.set_reader(ResourceFile::Local, patch::Reader::new(raw), 0, len);
        Box::new(patch::Reader::new(Built { overlay, map: local()? }))
    } else {
        let raw = local()?;
        let len = patch::Source::size(&raw);
        files.set_reader(ResourceFile::Local, patch::Reader::new(raw), 0, len);
        Box::new(patch::Reader::new(local()?))
    };
    Ok((Map::from_reader(reader).map_err(|why| why.to_string())?, files, applied))
}

fn image(map: &mut AnyMap, files: &mut ResourceFiles, paint: &Paint) -> (Option<TagId>, Option<Art>) {
    let id = map.tag(TagQuery::NameInGroup(&paint.tag.path, BITMAP)).ok().map(|tag| tag.id);
    let picture = id.and_then(|id| flat_picture::bitmap_picture(map, files, id, paint.image).ok()).map(Arc::new);
    (id, picture)
}

type Level<'a> = (&'a mut AnyMap, &'a mut ResourceFiles, TagId);

fn model(
    (before, before_files, old): Level<'_>,
    (after, after_files, new): Level<'_>,
    paint: &Paint,
) -> Result<Model, &'static str> {
    let old_meta = Metadata::read(before).ok();
    let new_meta = Metadata::read(after).ok();
    let mut names: Vec<_> = after.tags().iter().filter(|t| t.group == MODE).filter_map(|t| t.name.clone()).collect();
    let stem = |path: &str| path.rsplit('\\').next().unwrap_or(path).to_owned();
    let texture = stem(&paint.tag.path);
    names.sort_by_key(|name| (stem(name) != texture, name.clone()));
    let mut old_uses = HashMap::new();
    let mut new_uses = HashMap::new();
    let mut why = NO_MODEL;
    for name in names {
        let Some(right) = piece(after, after_files, new_meta.as_ref(), &name, (new, paint.image), &mut new_uses) else { continue };
        why = "No model shows this texture in both package states";
        let Some(left) = piece(before, before_files, old_meta.as_ref(), &name, (old, paint.image), &mut old_uses) else { continue };
        let nodes = rest_nodes(&left.model.model, &preview::Matrix::IDENTITY);
        if nodes != rest_nodes(&right.model.model, &preview::Matrix::IDENTITY) {
            why = "The model has a different rest pose with the package applied";
            continue;
        }
        let Some(bounds) = preview::posed_bounds(&left, &nodes) else { continue };
        let camera = preview::framing_fill(bounds, 0.7, 0.25, SIZE, 0.8);
        let sphere = crate::app::anim::sphere_of(Some(bounds));
        let name = says::name_of_tag(&format!("mode:{name}"));
        return Ok(Model { name, pieces: [left, right], nodes, camera, sphere });
    }
    Err(why)
}

/// Locate the exact image at a drawn material index. Shader references to
/// other images in the same tag do not make those images visible here.
fn piece(
    map: &mut AnyMap,
    files: &mut ResourceFiles,
    meta: Option<&Metadata>,
    name: &str,
    image: (TagId, usize),
    uses: &mut HashMap<TagId, bool>,
) -> Option<preview::Piece> {
    let mode = map.tag(TagQuery::NameInGroup(name, MODE)).ok()?.id;
    let shaders = tags::model::material_shaders(map, mode, meta).ok()?;
    let wanted: HashSet<_> = shaders.iter().enumerate().filter_map(|(slot, &shader)| {
        let uses_image = *uses.entry(shader).or_insert_with(|| {
            native_render::load::shader_bitmaps(map, shader).is_ok_and(|(_, bitmaps)| bitmaps.contains(&image.0))
                && preview::base_map_of(map, shader) == Some(image)
        });
        uses_image.then_some(slot)
    }).collect();
    if wanted.is_empty() {
        return None;
    }
    let piece = preview::render_model(map, files, mode).ok()?;
    piece.model.model.draws.iter().any(|draw| wanted.contains(&usize::from(draw.material)) && !piece.untextured.contains(&draw.material)).then_some(piece)
}

#[cfg(test)]
mod tests {
    use ::workspace::patches::RawOp;
    use content::package::Maps;

    use super::*;
    use crate::app::graph::tests::Temp;

    const PAINT: &str = "sources/paint.png";
    const RGBA: [u8; 4] = [32, 96, 224, 255];

    fn raw(id: &str, image: u32) -> Patch {
        Patch {
            id: id.into(),
            label: None,
            tag: "bitm:objects\\vehicle\\paint".into(),
            maps: Maps::default(),
            on: true,
            block: Vec::new(),
            set: Vec::new(),
            raw: Some(RawOp { image: Some(image), source: PAINT.into(), inputs: Vec::new(), was: None }),
            new: None,
            take: None,
        }
    }

    #[test]
    fn paint_uses_the_selected_patch_image_in_a_grouped_bitmap() {
        let patches = [raw("p-0001", 0), raw("p-0002", 3)];
        let lead = RowKey::Patch("p-0002".into());
        let chosen = paint(Some(&lead), &patches, None).unwrap();
        assert_eq!(chosen.image, 3);
        assert_eq!(chosen.tag, patches[0].key().unwrap());
        assert_eq!(chosen.file, PAINT);
    }

    #[test]
    fn a_saved_replacement_has_a_flat_fallback_without_a_level() {
        let temp = Temp::new("holds-texture");
        let root = temp.path("data");
        let package = "paint";
        package_doc::new(&root, package, "Paint").unwrap();
        let dir = dir_of(&root, package).unwrap().unwrap();
        std::fs::create_dir(dir.join("sources")).unwrap();
        let file = std::fs::File::create(dir.join(PAINT)).unwrap();
        assets::png::write_rgba(file, 1, 1, &RGBA).unwrap();
        package_doc::item_add(&root, package, &serde_json::json!({
            "kind": "bitmap", "source": PAINT, "tag": "objects/vehicle/paint", "like": 3,
        }), None).unwrap();
        let lead = RowKey::Item(PAINT.into());
        let shown = read_texture(&root, package, Some(&lead), &GameSet::default(), None, true);
        assert_eq!(shown.model.err(), Some(NO_LEVEL));
        assert!(shown.source);
        assert_eq!(shown.missing_before, "Open a level to see the original image");
        let Sides::Pictures { before: None, after: Some(after), pixels: true, .. } = shown.flat else {
            panic!("the saved texture should be shown by itself");
        };
        assert_eq!(after.rgba, RGBA);
    }

    #[test]
    fn a_new_picture_names_its_missing_original() {
        let temp = Temp::new("holds-new-texture");
        let root = temp.path("data");
        let package = "paint";
        package_doc::new(&root, package, "Paint").unwrap();
        let dir = dir_of(&root, package).unwrap().unwrap();
        std::fs::create_dir(dir.join("sources")).unwrap();
        let file = std::fs::File::create(dir.join(PAINT)).unwrap();
        assets::png::write_rgba(file, 1, 1, &RGBA).unwrap();
        package_doc::item_add(&root, package, &serde_json::json!({
            "kind": "bitmap", "source": PAINT, "tag": "objects/vehicle/paint",
        }), None).unwrap();
        let lead = RowKey::Item(PAINT.into());
        let shown = read_texture(&root, package, Some(&lead), &GameSet::default(), None, true);
        assert_eq!(shown.model.err(), Some(FILE));
        assert_eq!(shown.missing_before, NO_ORIGINAL);
        assert!(matches!(shown.flat, Sides::Pictures { before: None, after: Some(_), pixels: true, .. }));
    }
}
