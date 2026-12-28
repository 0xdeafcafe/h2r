//! The pictures of what Paint lays (docs/apps/studio/level-palettes.md,
//! "Pictures"): each thing of the palettes, and each material a ground can be
//! made of. A worker reads one off the player's own disc, draws it and keeps
//! it by disc ([`ThumbCache`]), so it is made once.
//!
//! The command pane asks for any tag's, larger ([`App::tag_picture`]).
//!
//! A pane asks for those it shows. A few wait at once, so a scroll past a
//! thousand things draws those it stops on. The worker keeps the map and the
//! level it read last, and reads a thing that several maps have out of the
//! one that is open. A thing of Halo 1 or Halo 3 is read out of a converted
//! level ([`super::store_models`]).

mod ahead;
mod assemble;
mod cutout;
mod draw;
mod kinds;

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufReader, Read, Seek};
use std::sync::Arc;

use assets::ResourceFiles;
use blockout_build::ground::{self, Found, Laid};
use blockout_build::materials::{Resolved, Starter};
use content_hash::Hasher;
use editor_core::MapSource;
use level_palettes::{Entry, Kind, Palette, Place, Source};
use level_read::sight::Standing;
use map::{FourCC, Map, TagId, TagQuery};
use scenario_edit::native_view::preview::{Matrix, Piece};
use tags::object::Context;
use tags::repo::TagKey;

use super::App;
use super::map_pack::Picture;
use super::flat_picture::bitmap_picture;
use super::store_models::{self, StoreHome};
use super::tags_side::{Job, Located, Thumb, ThumbCache, ThumbKey};
use assemble::{draw_thumbnail, model};
use draw::{Skin, Tri};

/// Goes up when a thing is drawn another way, so the kept ones are not used.
const RULES: u32 = 5;
/// Pictures the worker has waiting at once.
const WAITING: usize = 6;
/// Pictures held before the store starts again (they are on disk).
const HELD: usize = 600;

/// The pictures of one disc.
#[derive(Default)]
pub(crate) struct ObjectPictures {
    /// Its key, and where it is. None for a disc that is not whole.
    disc: Option<(String, Option<Arc<MapSource>>)>,
    cache: ThumbCache,
    cutouts: cutout::Cutouts,
    /// What stands for a kind of thing, whatever is on show.
    kinds: kinds::Kinds,
    asked: usize,
    turn: u32,
}

impl ObjectPictures {
    /// Whether the worker has pictures to draw.
    pub(crate) fn waiting(&self) -> bool {
        self.cache.pending() > 0
    }

    /// Goes up when the store starts again: what was uploaded of the old one
    /// can go.
    pub(crate) fn turn(&self) -> u32 {
        self.turn
    }

    fn start(&mut self, disc: Option<(String, Option<Arc<MapSource>>)>) {
        let cache = if cfg!(test) {
            ThumbCache::default()
        } else {
            ThumbCache::at(kept_in())
        };
        std::mem::take(&mut self.cache).leave();
        let kinds = std::mem::take(&mut self.kinds);
        *self = Self { disc, cache, cutouts: Default::default(), kinds, asked: 0, turn: self.turn + 1 };
    }
}

/// Where the pictures are kept, whatever the disc.
fn kept_in() -> std::path::PathBuf {
    agent_proto::cache_dir().join("studio").join("object-pictures")
}

pub(super) use ahead::ahead;
pub(crate) use cutout::Stands;
use cutout::MODELS;

/// The kinds that are parts of a model and have no look of their own: the
/// model of the same name is drawn.
const PARTS: [&[u8; 4]; 3] = [b"jmad", b"coll", b"phmo"];

/// Whether a tag of `group` is seen by the model of its name.
pub(crate) fn seen_by_its_model(group: FourCC) -> bool {
    PARTS.contains(&&group.0)
}

/// What a picture is made from.
#[derive(Clone, Debug, PartialEq)]
enum What {
    /// An object tag of any of these maps. `leafy` when it is a plant.
    Model { group: String, path: String, maps: Vec<String>, leafy: bool },
    /// The first picture of a shader or a bitmap, whole.
    Sheet { group: FourCC, path: String, maps: Vec<String> },
    /// Picture `image` of a bitmap, as it is.
    Image { path: String, image: usize, maps: Vec<String> },
    /// An object of a level's own geometry: the level, its structure and the
    /// object's number there.
    Loose(Vec<(String, u32, u32)>),
    /// A material of `ground_edit::materials`.
    Ground(&'static ground_edit::materials::Source),
    /// Another shader a ground can be made of.
    Shader { path: String, map: String },
    /// An object tag of a converted level.
    Stored { home: StoreHome, group: FourCC, path: String },
}

impl What {
    /// None for what is not seen, or has no picture.
    fn thing(entry: &Entry) -> Option<What> {
        let maps = entry.maps.clone();
        match &entry.source {
            Source::Level(spots) => Some(What::Loose(spots.iter().map(|s| (s.level.clone(), s.bsp, s.object)).collect())),
            Source::Tag { group, path } => match entry.kind {
                Kind::Sound => None,
                Kind::Decorator => Some(What::Sheet { group: tags::shader::SHAD, path: entry.materials.first()?.clone(), maps }),
                Kind::Decal => Some(What::Sheet { group: tags::shader::BITM, path: entry.materials.first()?.clone(), maps }),
                _ => {
                    let leafy = entry.place == Place::Palette(Palette::Plants);
                    Some(What::Model { group: group.clone(), path: path.clone(), maps, leafy })
                }
            },
        }
    }

    /// None for a kind of tag that is not seen.
    fn tag(key: &TagKey, maps: Vec<String>) -> Option<What> {
        let (group, path) = (key.group, key.path.clone());
        match &group.0 {
            b"bitm" | b"shad" => Some(What::Sheet { group, path, maps }),
            g if MODELS.contains(&g) || PARTS.contains(&g) => Some(What::Model { group: group.to_string(), path, maps, leafy: false }),
            _ => None,
        }
    }

    fn material(name: &str) -> Option<What> {
        if let Some(source) = ground_edit::materials::source(name) {
            return Some(What::Ground(source));
        }
        let starter = Starter::builtin().ok()?;
        let Ok(Resolved::Base(path)) = starter.resolve(name) else { return None };
        let map = starter.map_of_path(&path)?.to_owned();
        Some(What::Shader { path, map })
    }
}

/// The name a picture of `id` of the disc `disc` is kept under.
fn key(disc: &str, id: &str) -> ThumbKey {
    let mut all = Hasher::default();
    all.update(&RULES.to_le_bytes());
    all.update(disc.as_bytes());
    all.update(id.as_bytes());
    let text = all.finish().to_string();
    let half = |at: usize| text.get(at..at + 8).and_then(|t| u32::from_str_radix(t, 16).ok()).unwrap_or_default();
    ThumbKey { checksum: half(0), tag: half(8) }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Poll the existing thumbnail worker before looking up visible rows.
    pub(crate) fn begin_object_cutouts(&mut self) {
        self.pictures_turn();
        self.start_cutouts();
    }

    fn library_model(&mut self, key: &TagKey, maps: impl FnOnce(&App) -> Vec<String>) -> Stands {
        if self.object_thumbnails.disc.as_ref().and_then(|(_, source)| source.as_ref()).is_none() {
            return self.local_model(key);
        }
        // Share the large preview with the command pane. A tag confined
        // to an imported level can still be present in the open map.
        match self.tag_picture(key, true, |app| {
            let mut names = maps(app);
            if names.is_empty() {
                names.extend(app.shown_map_name().map(str::to_owned));
            }
            names
        }) {
            Stands::Never => self.local_model(key),
            state => state,
        }
    }

    /// The picture of `id` of the palettes, asked for when it is new. None
    /// until it is there, and for what has none.
    pub(crate) fn object_picture(&mut self, id: &str) -> Option<Arc<Picture>> {
        let Some(key) = super::place_bring::key_of(id).filter(super::cross_game::is_converted) else {
            return self.pictured(id, |app, _| What::thing(app.palettes.known()?.get(id)?));
        };
        // A thing of Halo 1 or Halo 3, which its store holds.
        self.pictured(id, |app, disc| {
            let home = app.store_home(disc, &key).ok()?;
            Some(What::Stored { home, group: key.group, path: key.path.clone() })
        })
    }

    /// The picture of a ground's material, as [`Self::object_picture`].
    pub(crate) fn material_picture(&mut self, name: &str) -> Option<Arc<Picture>> {
        self.pictured(name, |_, _| What::material(name))
    }

    /// The picture of the tag `key`, larger than a palette's. It is asked
    /// for, when it is new, only if `ask`; `maps` are those that have it, the
    /// best to read first. A tag as the disc has it: not the draft.
    pub(crate) fn tag_picture(&mut self, key: &TagKey, ask: bool, maps: impl FnOnce(&mut App) -> Vec<String>) -> Stands {
        if What::tag(key, Vec::new()).is_none() {
            return Stands::Never;
        }
        self.pictures_turn();
        let thing = format!("tag:{}:{}", key.group, key.path);
        let id = format!("large:{thing}");
        let small = match self.object_thumbnails.cache.get(&id) {
            Thumb::Ready(picture) => return Stands::Ready(Arc::clone(picture)),
            Thumb::Failed(_) => return Stands::Never,
            _ => match self.object_thumbnails.cache.get(&thing) {
                Thumb::Ready(small) => Some(Arc::clone(small)),
                _ => None,
            },
        };
        if ask && matches!(self.object_thumbnails.cache.get(&id), Thumb::Unasked) && self.object_thumbnails.cache.pending() < WAITING {
            // The palettes know a plant, whose leaves are cut out.
            let known = self.palettes.known().and_then(|all| What::thing(all.get(&thing)?));
            let what = if super::cross_game::is_converted(key) {
                self.object_thumbnails.disc.as_ref()
                    .and_then(|(_, source)| self.store_home(source.as_ref()?, key).ok())
                    .map(|home| What::Stored { home, group: key.group, path: key.path.clone() })
            } else {
                known.or_else(|| What::tag(key, maps(self)))
            };
            self.draws(&id, what, draw::LARGE);
        }
        Stands::Coming(small)
    }

    /// The store is this disc's, with what the worker has finished in it.
    fn pictures_turn(&mut self) {
        self.palettes_turn();
        let disc = self.palettes.disc();
        let kept = &self.object_thumbnails;
        if kept.disc.as_ref().map(|(key, _)| key.as_str()) != disc || kept.asked >= HELD {
            let disc = disc.map(str::to_owned).map(|key| (key, self.whole_disc().map(Arc::new)));
            self.object_thumbnails.start(disc);
        }
        self.object_thumbnails.cache.poll();
    }

    fn pictured(&mut self, id: &str, what: impl FnOnce(&App, &MapSource) -> Option<What>) -> Option<Arc<Picture>> {
        self.pictures_turn();
        match self.object_thumbnails.cache.get(id) {
            Thumb::Ready(picture) => return Some(Arc::clone(picture)),
            Thumb::Unasked if self.object_thumbnails.cache.pending() < WAITING => {}
            _ => return None,
        }
        let what = self.object_thumbnails.disc.as_ref().and_then(|(_, source)| source.clone()).and_then(|disc| what(self, &disc));
        self.draws(id, what, draw::SIZE);
        None
    }

    /// Have the worker draw `what`, `size` large, as `id`.
    fn draws(&mut self, id: &str, what: Option<What>, size: [u32; 2]) {
        let disc = self.object_thumbnails.disc.as_ref().and_then(|(key, source)| Some((key.clone(), source.clone()?)));
        let kept = &mut self.object_thumbnails;
        let (Some((disc, source)), Some(what)) = (disc, what) else {
            kept.cache.fail(id, "there is nothing to draw");
            return;
        };
        kept.asked += 1;
        // A level converted again has other pictures.
        let key = match &what {
            What::Stored { home, .. } => key(&disc, &format!("{id} of {}", home.mark())),
            _ => key(&disc, id),
        };
        let job: Job = Box::new(move || Ok(Located { key, render: Box::new(move || drawn(disc, source, &what, size)) }));
        kept.cache.request(id, job);
    }
}

/// What the worker keeps of the disc it draws from.
struct Desk {
    disc: String,
    source: Arc<MapSource>,
    map: Option<OpenMap>,
    /// The level read last, by name.
    standing: Option<(String, Standing)>,
    /// How each shader lies on its level: grass and dirt are often one's.
    laid: HashMap<&'static str, Laid>,
}

struct OpenMap {
    name: String,
    map: Map<BufReader<File>>,
    /// Its tags, read for the first model.
    ctx: Option<Context>,
    files: ResourceFiles,
}

thread_local! {
    static DESK: RefCell<Option<Desk>> = const { RefCell::new(None) };
}

/// Closes this thread's disc, and what its maps are drawn with.
pub(super) fn let_go() {
    DESK.take();
}

fn drawn(disc: String, source: Arc<MapSource>, what: &What, size: [u32; 2]) -> Result<Picture, String> {
    DESK.with(|desk| {
        let mut desk = desk.borrow_mut();
        if desk.as_ref().is_none_or(|d| d.disc != disc) {
            *desk = Some(Desk { disc, source, map: None, standing: None, laid: HashMap::new() });
        }
        desk.as_mut().ok_or("no disc")?.draw(what, size)
    })
}

/// Which of `of` is `open`, else the first.
fn nearest<'a>(open: Option<&str>, of: impl Iterator<Item = &'a str> + Clone) -> Option<usize> {
    let at = of.clone().position(|name| Some(name) == open);
    at.or_else(|| of.clone().next().map(|_| 0))
}

fn said(e: impl std::fmt::Display) -> String {
    format!("{e:#}")
}

impl Desk {
    fn draw(&mut self, what: &What, size: [u32; 2]) -> Result<Picture, String> {
        match what {
            What::Model { group, path, maps, leafy } => {
                let group = tags::defs::parse_fourcc(group).ok_or("no such kind of tag")?;
                self.opened(maps)?.model(group, path, *leafy, size)
            }
            What::Sheet { group, path, maps } => {
                let open = self.opened(maps)?;
                let id = open.tag(*group, path)?;
                let sheet = open.sheet(*group, id, path)?;
                draw::sheet(sheet.width, sheet.height, sheet.rgba, size)
            }
            What::Image { path, image, maps } => {
                let open = self.opened(maps)?;
                let id = open.tag(tags::shader::BITM, path)?;
                bitmap_picture(&mut open.map, &mut open.files, id, *image)
            }
            What::Loose(spots) => self.loose(spots, size),
            What::Ground(source) => self.ground(source),
            What::Stored { home, group, path } => store_models::with(home, |open| {
                let id = open.tag(*group, path)?;
                model(&mut open.map, &mut open.ctx, &mut open.files, (*group, id), false, size)
            }),
            What::Shader { path, map } => {
                let open = self.opened(std::slice::from_ref(map))?;
                let id = open.tag(tags::shader::SHAD, path)?;
                let sheet = open.sheet(tags::shader::SHAD, id, path)?;
                draw::ground(sheet.width, sheet.height, &sheet.rgba)
            }
        }
    }

    /// One of `maps`, the open one if it is among them.
    fn opened(&mut self, maps: &[String]) -> Result<&mut OpenMap, String> {
        let open = self.map.as_ref().map(|m| m.name.as_str());
        let at = nearest(open, maps.iter().map(String::as_str)).ok_or("no map has it")?;
        if open != Some(maps[at].as_str()) {
            self.map = None;
            let name = maps[at].clone();
            let map = self.source.open_map(&name).map_err(said)?;
            let files = level_read::looks::files(&self.source, &name).map_err(said)?;
            self.map = Some(OpenMap { name, map, ctx: None, files });
        }
        self.map.as_mut().ok_or_else(|| "no map is open".to_owned())
    }

    fn loose(&mut self, spots: &[(String, u32, u32)], size: [u32; 2]) -> Result<Picture, String> {
        let open = self.standing.as_ref().map(|(name, _)| name.as_str());
        let at = nearest(open, spots.iter().map(|(level, ..)| level.as_str())).ok_or("no level has it")?;
        let (level, bsp, object) = &spots[at];
        if open != Some(level.as_str()) {
            self.standing = None;
            self.standing = Some((level.clone(), Standing::open(&self.source, level).map_err(said)?));
        }
        let (_, standing) = self.standing.as_mut().ok_or("no level is open")?;
        let sight = standing.object(*bsp, *object).ok_or("nothing of it is drawn")?;
        let tris: Vec<Tri> =
            sight.faces.iter().map(|f| Tri { at: f.corners.map(|c| c.position), uv: f.corners.map(|c| c.uv), skin: f.skin }).collect();
        let skins: Vec<Option<Skin>> =
            sight.skins.into_iter().map(|s| s.picture.and_then(|p| Skin::new(p.width, p.height, p.rgba, s.cut_out))).collect();
        draw::object(&tris, &skins, size, 1.0, None)
    }

    fn ground(&mut self, source: &'static ground_edit::materials::Source) -> Result<Picture, String> {
        let mut raw = self.source.resources(source.map).map_err(said)?;
        let known = self.laid.get(source.shader).cloned();
        let OpenMap { map, files, .. } = self.opened(&[source.map.to_owned()])?;
        let found = Found::open(map, source).map_err(said)?;
        let laid = match known {
            Some(laid) => laid,
            None => ground::laid(map, &mut raw, found.shader).map_err(said)?.ok_or("no face of the level is drawn with it")?,
        };
        let mut picture = |id: TagId| {
            let p = bitmap_picture(map, files, id, 0).ok()?;
            Some(ground::Picture { width: p.width, height: p.height, rgba: p.rgba })
        };
        let tile = found.tile(&laid, &mut picture).ok_or("a picture of it does not read")?;
        self.laid.insert(source.shader, laid);
        draw::ground(tile.width, tile.height, &tile.rgba)
    }
}

impl OpenMap {
    fn tag(&self, group: FourCC, path: &str) -> Result<TagId, String> {
        self.map.tag(TagQuery::NameInGroup(path, group)).map(|t| t.id).map_err(|e| format!("{path}: {e}"))
    }

    /// The tag whose look is that of `path`: itself, or for a model's part
    /// the model of its name.
    fn seen(&self, group: FourCC, path: &str) -> Result<(FourCC, TagId), String> {
        if !seen_by_its_model(group) {
            return Ok((group, self.tag(group, path)?));
        }
        let of = |g: &[u8; 4]| Some((FourCC(*g), self.tag(FourCC(*g), path).ok()?));
        of(b"mode").or_else(|| of(b"hlmt")).ok_or_else(|| format!("no model is named {path}"))
    }

    /// The object or model tag `path` at rest.
    fn model(&mut self, group: FourCC, path: &str, leafy: bool, size: [u32; 2]) -> Result<Picture, String> {
        let (group, id) = self.seen(group, path)?;
        model(&mut self.map, &mut self.ctx, &mut self.files, (group, id), leafy, size)
    }

    /// The first picture of the shader or bitmap `id`.
    fn sheet(&mut self, group: FourCC, id: TagId, path: &str) -> Result<Picture, String> {
        let Self { map, files, .. } = self;
        if group == tags::shader::BITM {
            return bitmap_picture(map, files, id, 0);
        }
        let read = structure_import::level::shader_picture(map, files, id, path, &mut HashMap::new(), &mut Vec::new());
        let p = read.ok_or_else(|| format!("{path} has no picture of its own"))?;
        Ok(Picture { width: p.width, height: p.height, rgba: p.rgba })
    }
}

/// A model at rest in Studio light, using the base textures of its materials.
pub(crate) fn thumbnail<R: Read + Seek>(
    map: &mut Map<R>,
    files: &mut ResourceFiles,
    piece: &Piece,
    leafy: bool,
    size: [u32; 2],
) -> Result<Picture, String> {
    draw_thumbnail(map, files, [(piece, Matrix::IDENTITY)], leafy, size, None)
}

/// A model and its variant's attachments in one Studio-lit thumbnail.
pub(crate) fn thumbnail_assembly<R: Read + Seek>(
    map: &mut Map<R>,
    files: &mut ResourceFiles,
    pieces: &[(Piece, Matrix)],
    leafy: bool,
    size: [u32; 2],
) -> Result<Picture, String> {
    draw_thumbnail(map, files, pieces.iter().map(|(piece, at)| (piece, *at)), leafy, size, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_row_and_hover_share_one_read_of_an_open_map_without_a_disc() {
        let dir = tempfile::tempdir().unwrap();
        let map = crate::api::anim::tests::anim_map(true);
        let (mut app, ..) = crate::app::tag_tests::app_with_registry(dir.path(), map, tags::registry::Registry::builtin());
        let key = TagKey::new(FourCC(*b"bipd"), r"invented\stickman");
        app.begin_object_cutouts();
        let small = app.object_icon(&key, |_| panic!("no other level is needed")).unwrap();
        assert_eq!([small.width, small.height], [40, 40]);
        let large = app.object_cutout(&key, |_| panic!("the same model")).unwrap();
        assert!(large.width > small.width || large.height > small.height);
        let rows = large.rgba.chunks_exact(4 * large.width as usize);
        for row in [rows.clone().next().unwrap(), rows.last().unwrap()] {
            assert!(row.as_chunks::<4>().0.iter().any(|p| p[3] != 0));
        }
        app.begin_object_cutouts();
        assert!(Arc::ptr_eq(&small, &app.object_icon(&key, |_| unreachable!()).unwrap()));
        assert!(Arc::ptr_eq(&large, &app.object_cutout(&key, |_| unreachable!()).unwrap()));
        let menu = TagKey::new(FourCC(*b"wgit"), "no model");
        assert!(app.object_icon(&menu, |_| unreachable!()).is_none());
    }

    #[test]
    fn a_picture_is_kept_by_its_disc_and_its_thing() {
        let one = key("0011223344556677", "tag:scen:a");
        assert_eq!(one, key("0011223344556677", "tag:scen:a"));
        assert_ne!(one, key("0011223344556677", "tag:scen:b"));
        assert_ne!(one, key("8899aabbccddeeff", "tag:scen:a"));
    }

    #[test]
    fn every_material_paint_offers_has_something_to_draw() {
        let app = App::new();
        for name in app.coat_offers() {
            assert!(What::material(name).is_some(), "{name}");
        }
        assert_eq!(What::material("dev"), None);
    }

    #[test]
    fn a_thing_is_read_out_of_the_map_that_is_open() {
        let maps = ["one", "two"];
        assert_eq!(nearest(Some("two"), maps.into_iter()), Some(1));
        assert_eq!(nearest(Some("three"), maps.into_iter()), Some(0));
        assert_eq!(nearest(None, std::iter::empty()), None);
    }

    #[test]
    fn with_no_disc_there_is_no_picture_and_nothing_waits() {
        let mut app = App::new();
        assert!(app.material_picture("ground/coagulation_grass").is_none());
        let key = TagKey::new(FourCC(*b"vehi"), "a\\cart");
        assert!(matches!(app.tag_picture(&key, false, |_| panic!("not asked")), Stands::Coming(None)));
        app.tag_picture(&key, true, |_| vec!["one".to_owned()]);
        assert!(matches!(app.tag_picture(&key, true, |_| panic!("asked once")), Stands::Never));
        assert!(!app.object_thumbnails.waiting());
    }

    #[test]
    fn a_tag_that_is_seen_has_something_to_draw() {
        let of = |group: &[u8; 4]| What::tag(&TagKey::new(FourCC(*group), "a\\cart"), vec!["one".to_owned()]);
        for group in MODELS.into_iter().chain(PARTS) {
            assert!(matches!(of(group), Some(What::Model { leafy: false, .. })), "{group:?}");
        }
        assert!(matches!(of(b"bitm"), Some(What::Sheet { .. })) && matches!(of(b"shad"), Some(What::Sheet { .. })));
        assert!(of(b"snd!").is_none() && of(b"scnr").is_none());
        assert!(seen_by_its_model(FourCC(*b"jmad")) && !seen_by_its_model(FourCC(*b"vehi")));
    }

    #[test]
    fn the_small_picture_stands_in_while_the_large_one_comes() {
        let mut app = App::new();
        let key = TagKey::new(FourCC(*b"vehi"), "a\\cart");
        let picture = Picture { width: 1, height: 1, rgba: vec![9; 4] };
        app.object_thumbnails.cache.put("tag:vehi:a\\cart", ThumbKey { checksum: 1, tag: 2 }, picture);
        assert!(matches!(app.tag_picture(&key, false, |_| Vec::new()), Stands::Coming(Some(_))));
    }
}
