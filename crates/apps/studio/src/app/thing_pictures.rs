//! The pictures of what Paint lays (docs/apps/studio/level-palettes.md,
//! "Pictures"): each thing of the palettes, and each material a ground can be
//! made of. A worker reads one off the player's own disc, draws it and keeps
//! it by disc ([`ThumbCache`]), so it is made once.
//!
//! A pane asks for those it shows. A few wait at once, so a scroll past a
//! thousand things draws those it stops on. The worker keeps the map and the
//! level it read last, and reads a thing that several maps have out of the
//! one that is open. A thing of Halo 1 or Halo 3 is read out of a converted
//! level ([`super::store_models`]).

mod draw;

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
use scenario_edit::native_view::preview;
use tags::object::Context;

use super::App;
use super::map_pack::Picture;
use super::store_models::{self, StoreHome};
use super::tag_browse::bitmap_picture;
use super::tags_side::{Job, Located, Thumb, ThumbCache, ThumbKey};
use draw::{Skin, Tri};

/// Goes up when a thing is drawn another way, so the kept ones are not used.
const RULES: u32 = 1;
/// Pictures the worker has waiting at once.
const WAITING: usize = 6;
/// Pictures held before the store starts again (they are on disk).
const HELD: usize = 600;

/// The pictures of one disc.
#[derive(Default)]
pub(crate) struct ThingPictures {
    /// Its key, and where it is. None for a disc that is not whole.
    disc: Option<(String, Option<Arc<MapSource>>)>,
    cache: ThumbCache,
    asked: usize,
    turn: u32,
}

impl ThingPictures {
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
            ThumbCache::at(agent_proto::cache_dir().join("studio").join("thing-pictures"))
        };
        *self = Self { disc, cache, asked: 0, turn: self.turn + 1 };
    }
}

/// What a picture is made from.
#[derive(Clone, Debug, PartialEq)]
enum What {
    /// An object tag of any of these maps. `leafy` when it is a plant.
    Model { group: String, path: String, maps: Vec<String>, leafy: bool },
    /// The first picture of a shader or a bitmap, whole.
    Sheet { group: FourCC, path: String, maps: Vec<String> },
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

impl App {
    /// The picture of `id` of the palettes, asked for when it is new. None
    /// until it is there, and for what has none.
    pub(crate) fn thing_picture(&mut self, id: &str) -> Option<Arc<Picture>> {
        let Some(key) = super::place_bring::key_of(id).filter(super::cross_game::is_converted) else {
            return self.pictured(id, |app, _| What::thing(app.palettes.known()?.get(id)?));
        };
        // A thing of Halo 1 or Halo 3, which its store holds.
        self.pictured(id, |app, disc| {
            let home = app.store_home(disc, &key).ok()?;
            Some(What::Stored { home, group: key.group, path: key.path.clone() })
        })
    }

    /// The picture of a ground's material, as [`Self::thing_picture`].
    pub(crate) fn material_picture(&mut self, name: &str) -> Option<Arc<Picture>> {
        self.pictured(name, |_, _| What::material(name))
    }

    fn pictured(&mut self, id: &str, what: impl FnOnce(&App, &MapSource) -> Option<What>) -> Option<Arc<Picture>> {
        self.palettes_turn();
        let disc = self.palettes.disc();
        let kept = &self.thing_pictures;
        if kept.disc.as_ref().map(|(key, _)| key.as_str()) != disc || kept.asked >= HELD {
            let disc = disc.map(str::to_owned).map(|key| (key, self.whole_disc().map(Arc::new)));
            self.thing_pictures.start(disc);
        }
        self.thing_pictures.cache.poll();
        match self.thing_pictures.cache.get(id) {
            Thumb::Ready(picture) => return Some(Arc::clone(picture)),
            Thumb::Unasked if self.thing_pictures.cache.pending() < WAITING => {}
            _ => return None,
        }
        let disc = self.thing_pictures.disc.as_ref().and_then(|(key, source)| Some((key.clone(), source.clone()?)));
        let what = disc.as_ref().and_then(|(_, source)| what(self, source));
        let kept = &mut self.thing_pictures;
        let (Some((disc, source)), Some(what)) = (disc, what) else {
            kept.cache.fail(id, "there is nothing to draw");
            return None;
        };
        kept.asked += 1;
        // A level converted again has other pictures.
        let key = match &what {
            What::Stored { home, .. } => key(&disc, &format!("{id} of {}", home.mark())),
            _ => key(&disc, id),
        };
        let job: Job = Box::new(move || Ok(Located { key, render: Box::new(move || drawn(disc, source, &what)) }));
        kept.cache.request(id, job);
        None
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

fn drawn(disc: String, source: Arc<MapSource>, what: &What) -> Result<Picture, String> {
    DESK.with(|desk| {
        let mut desk = desk.borrow_mut();
        if desk.as_ref().is_none_or(|d| d.disc != disc) {
            *desk = Some(Desk { disc, source, map: None, standing: None, laid: HashMap::new() });
        }
        desk.as_mut().ok_or("no disc")?.draw(what)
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
    fn draw(&mut self, what: &What) -> Result<Picture, String> {
        match what {
            What::Model { group, path, maps, leafy } => {
                let group = tags::defs::parse_fourcc(group).ok_or("no such kind of tag")?;
                self.opened(maps)?.model(group, path, *leafy)
            }
            What::Sheet { group, path, maps } => {
                let open = self.opened(maps)?;
                let id = open.tag(*group, path)?;
                let sheet = open.sheet(*group, id, path)?;
                draw::sheet(sheet.width, sheet.height, sheet.rgba)
            }
            What::Loose(spots) => self.loose(spots),
            What::Ground(source) => self.ground(source),
            What::Stored { home, group, path } => store_models::with(home, |open| {
                let id = open.tag(*group, path)?;
                model(&mut open.map, &mut open.ctx, &mut open.files, id, false)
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

    fn loose(&mut self, spots: &[(String, u32, u32)]) -> Result<Picture, String> {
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
        draw::thing(&tris, &skins)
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

    fn model(&mut self, group: FourCC, path: &str, leafy: bool) -> Result<Picture, String> {
        let id = self.tag(group, path)?;
        model(&mut self.map, &mut self.ctx, &mut self.files, id, leafy)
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

/// Object `id` of `map` at rest. What is seen through is left out, but for
/// leaves, which are cut out.
fn model<R: Read + Seek>(
    map: &mut Map<R>,
    ctx: &mut Option<Context>,
    files: &mut ResourceFiles,
    id: TagId,
    leafy: bool,
) -> Result<Picture, String> {
    if ctx.is_none() {
        *ctx = Some(Context::read(map).map_err(|e| format!("the map's tags: {e}"))?);
    }
    let piece = preview::object(map, ctx.as_ref().ok_or("no tags")?, files, id, None)?;
    let through = preview::see_through_maps(map, files, &piece).unwrap_or_default();
    let model = &piece.model.model;
    let (mut tris, mut skins) = (Vec::new(), Vec::new());
    let mut known: HashMap<(u16, bool), Option<usize>> = HashMap::new();
    let parts = model.draws.iter().map(|d| (d, false)).chain(model.transparents.iter().map(|d| (d, true)));
    for (part, clear) in parts {
        let skin = *known.entry((part.material, clear)).or_insert_with(|| {
            let image = if clear { through.get(&part.material) } else { piece.model.base_map(part.material) };
            let skin = image.and_then(|i| Skin::new(i.width, i.height, i.rgba.clone(), clear || leafy));
            (!clear || skin.as_ref().is_some_and(|s| s.holes)).then(|| {
                skins.push(skin);
                skins.len() - 1
            })
        });
        let from = part.first_index as usize;
        let (Some(skin), Some(corners)) = (skin, model.indices.get(from..from + part.index_count as usize)) else { continue };
        for t in corners.as_chunks::<3>().0 {
            let [Some(a), Some(b), Some(c)] = t.map(|i| model.vertices.get(i as usize)) else { continue };
            tris.push(Tri { at: [a, b, c].map(|v| v.position), uv: [a, b, c].map(|v| v.uv), skin });
        }
    }
    draw::thing(&tris, &skins)
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert!(!app.thing_pictures.waiting());
    }
}
