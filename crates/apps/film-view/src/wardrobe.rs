//! The people, the props and the animations of one map, read on a thread of
//! its own. A picture asks for what it needs and draws with what is there.
//!
//! ```text
//!  Wardrobe::thing, ::clip ─(asked once)─> the thread ─> Got::Ready | Got::Not
//!                          <─(None until then)──────────┘
//! ```

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
#[cfg(feature = "levels")]
use std::sync::mpsc;

use film_stage::math::Vec3;
use level_objects::Seams;
use level_objects::host::{HostObjects, change_colours_in};
#[cfg(feature = "levels")]
use level_view::read;
use level_view::scene;
#[cfg(feature = "levels")]
use level_view::wire::OpenParams;
use map::{FourCC, NativeMap, RawPointer, TagId};
use scenario_edit::native_view::SkeletonNode;
use scenario_edit::native_view::preview;
use scenario_edit::object_collision;
#[cfg(feature = "levels")]
use scenario_edit::render::lock;
use tags::anim::{AnimationGraph, AnimationType};
use tags::anim_move::{self, Step};
use tags::anim_sample::AnimationClip;
use tags::object::Context;
use tags::sound::ResourceReader;

/// A person's or a prop's model, ready to pose and to draw.
pub struct Thing {
    pub definition: TagId,
    pub objects: Mutex<HostObjects>,
    pub defaults: Option<frame_scene::Defaults>,
    /// What it is painted, in the variant that was asked for: the rank of an
    /// elite is nothing else.
    pub colours: Option<[[f32; 3]; 4]>,
    /// Its shape, for what is worked out of it here: the mouse, the shadows
    /// on the floor and the outline.
    pub model: native_render::model::Model,
    pub skeleton: Vec<SkeletonNode>,
    pub names: Vec<Option<String>>,
    /// Where each hand holds things, the left first: a node and a place on it.
    pub tips: [Option<(usize, Vec3)>; 2],
}

/// An animation of a graph, for the nodes of the model that asked for it.
pub struct Clip {
    pub clip: AnimationClip,
    /// The graph's node for each of the model's.
    pub nodes: Vec<Option<usize>>,
    pub frames: usize,
    /// The frame it goes on from after its last.
    pub back: usize,
    pub overlay: bool,
    /// How far it has carried its body by each frame.
    pub path: Vec<Step>,
}

pub(crate) type Dress = (String, Option<String>);
pub(crate) type Named = (String, String);

pub enum Got<T> {
    Asked,
    Ready(Arc<T>),
    Not(String),
}

impl<T> Clone for Got<T> {
    fn clone(&self) -> Self {
        match self {
            Self::Asked => Self::Asked,
            Self::Ready(t) => Self::Ready(Arc::clone(t)),
            Self::Not(why) => Self::Not(why.clone()),
        }
    }
}

#[derive(Default)]
pub(crate) struct Shelf {
    pub(crate) things: HashMap<Dress, Got<Thing>>,
    pub(crate) clips: HashMap<Named, Got<Clip>>,
    #[cfg(feature = "levels")]
    failed: Option<String>,
}

#[cfg(feature = "levels")]
enum Want {
    Thing(Dress),
    Clip(Named),
}

#[cfg(feature = "levels")]
pub struct Wardrobe {
    shelf: Arc<Mutex<Shelf>>,
    wants: mpsc::Sender<Want>,
}

#[cfg(feature = "levels")]
impl Wardrobe {
    pub fn open(ctx: gfx::GfxContext, open: OpenParams) -> Self {
        let shelf = Arc::new(Mutex::new(Shelf::default()));
        let (wants, wanted) = mpsc::channel();
        let theirs = Arc::clone(&shelf);
        let name = open.name.clone();
        let work = move || {
            if let Err(why) = serve(&ctx, &open, &wanted, &theirs) {
                lock(&theirs).failed = Some(format!("{name}: {why}"));
            }
        };
        if let Err(e) = std::thread::Builder::new().name("film wardrobe".into()).spawn(work) {
            lock(&shelf).failed = Some(format!("starting the reader: {e}"));
        }
        Self { shelf, wants }
    }

    /// The model of `object` in `variant`.
    pub fn thing(&self, object: &str, variant: Option<&str>) -> Got<Thing> {
        let key = (object.to_owned(), variant.map(str::to_owned));
        let mut shelf = lock(&self.shelf);
        if let Some(why) = &shelf.failed {
            return Got::Not(why.clone());
        }
        if let Some(got) = shelf.things.get(&key) {
            return got.clone();
        }
        let _ = self.wants.send(Want::Thing(key.clone()));
        shelf.things.insert(key, Got::Asked);
        Got::Asked
    }

    /// The animation `name` of the graph `object` plays.
    pub fn clip(&self, object: &str, name: &str) -> Got<Clip> {
        let key = (object.to_owned(), name.to_owned());
        let mut shelf = lock(&self.shelf);
        if let Some(why) = &shelf.failed {
            return Got::Not(why.clone());
        }
        if let Some(got) = shelf.clips.get(&key) {
            return got.clone();
        }
        let _ = self.wants.send(Want::Clip(key.clone()));
        shelf.clips.insert(key, Got::Asked);
        Got::Asked
    }
}

struct Raw<'a>(&'a mut assets::ResourceFiles);

impl ResourceReader for Raw<'_> {
    fn check(&self, p: RawPointer, size: u32) -> tags::Result<()> {
        let length = self.0.length(p.file).ok_or(tags::Error::MissingResource(p.file))?;
        if u64::from(p.offset) + u64::from(size) > length {
            return Err(tags::Error::ResourceBounds { file: p.file, offset: p.offset, size, length });
        }
        Ok(())
    }

    fn read_raw(&mut self, p: RawPointer, size: u32) -> tags::Result<Vec<u8>> {
        self.check(p, size)?;
        self.0.read(p.file, p.offset, size).map_err(|_| tags::Error::Invalid("a raw resource file did not read"))
    }
}

/// Opens the map once more, for a reader that keeps it.
pub(crate) type Opens = Box<dyn Fn() -> Result<scene::Files, String>>;

pub(crate) struct Open {
    ctx: gfx::GfxContext,
    again: Opens,
    tables: scene::Tables,
    map: NativeMap,
    files: assets::ResourceFiles,
    tags: Context,
    graphs: HashMap<TagId, Arc<AnimationGraph>>,
}

impl Open {
    pub(crate) fn new(ctx: &gfx::GfxContext, again: Opens, tables: scene::Tables) -> Result<Self, String> {
        let (mut map, files) = again()?;
        let tags = Context::read(&mut map).map_err(|e| e.to_string())?;
        Ok(Self { ctx: ctx.clone(), again, tables, map, files, tags, graphs: HashMap::new() })
    }

    /// Lets go of what is kept between reads.
    #[cfg(not(feature = "levels"))]
    pub(crate) fn forget(&mut self) {
        self.graphs.clear();
    }
}

#[cfg(feature = "levels")]
fn serve(ctx: &gfx::GfxContext, open: &OpenParams, wanted: &mpsc::Receiver<Want>, shelf: &Mutex<Shelf>) -> Result<(), String> {
    let source = read::source(open)?;
    let (_, tables, _) = read::tables(open);
    let mut open = Open::new(ctx, Box::new(move || scene::files(&source)), tables)?;
    // It ends when the wardrobe goes.
    for want in wanted {
        match want {
            Want::Thing(key) => {
                let got = open.thing(&key.0, key.1.as_deref());
                let got = got.map_or_else(|why| Got::Not(format!("{}: {why}", key.0)), |t| Got::Ready(Arc::new(t)));
                lock(shelf).things.insert(key, got);
            }
            Want::Clip(key) => {
                let got = open.clip(&key.0, &key.1);
                let got = got.map_or_else(|why| Got::Not(format!("{}: {why}", key.1)), |c| Got::Ready(Arc::new(c)));
                lock(shelf).clips.insert(key, got);
            }
        }
    }
    Ok(())
}

/// `group:path`, with either slash.
fn split(object: &str) -> Result<(FourCC, String), String> {
    let (group, path) = object.split_once(':').ok_or("a thing is named by its group and path, such as bipd:objects/characters/marine/marine")?;
    let group: [u8; 4] = group.as_bytes().try_into().map_err(|_| format!("no group {group}"))?;
    Ok((FourCC(group), path.replace('/', "\\")))
}

impl Open {
    fn tag(&self, object: &str) -> Result<TagId, String> {
        let (group, path) = split(object)?;
        let named = |t: &&tags::object::CatalogTag| t.group == group && t.name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(&path));
        self.tags.catalog.tags.values().find(named).map(|t| t.id).ok_or_else(|| "the map has no such thing".to_owned())
    }

    pub(crate) fn thing(&mut self, object: &str, variant: Option<&str>) -> Result<Thing, String> {
        let tag = self.tag(object)?;
        let (definition, _) = object_collision::resolve(&self.tags, tag)?;
        let piece = preview::object(&mut self.map, &self.tags, &mut self.files, definition, variant)?;
        let tables = &self.tables;
        let (map, files) = (self.again)()?;
        let (device, queue) = (&self.ctx.device, &self.ctx.queue);
        let mut objects = HostObjects::load_to_dress(
            map,
            files,
            tables.palettes.clone(),
            tables.formats.clone(),
            &[definition],
            device,
            queue,
            Seams::ALONE,
        )?;
        if objects.nodes_of(definition).is_none() {
            return Err(objects.gaps().first().cloned().unwrap_or_else(|| "it has no model".to_owned()));
        }
        if variant.is_some() {
            let worn = piece.picked.iter().map(|(region, p)| (region.clone(), Some(p.clone())));
            let picks: Vec<(String, Option<String>)> = worn.chain(piece.left_off.iter().map(|r| (r.clone(), None))).collect();
            let dress = objects.dress(definition, |geo| preview::picked_model(geo, &picks))?;
            objects.wear(definition, &dress);
        }
        let look = variant.and_then(|name| preview::string_id(&self.tags, name));
        let colours = change_colours_in(&self.tags, definition, look);
        // A model with no markers holds nothing.
        let markers = preview::markers(&self.tags, piece.mode)?;
        let tip = |name: &str| markers.iter().find(|m| m.name == name).map(|m| (m.node, m.translation));
        Ok(Thing {
            definition,
            objects: Mutex::new(objects),
            defaults: tables.defaults,
            colours,
            tips: [tip("left_hand"), tip("right_hand")],
            model: piece.model.model,
            skeleton: piece.skeleton,
            names: piece.node_names,
        })
    }

    fn graph(&mut self, id: TagId) -> Result<Arc<AnimationGraph>, String> {
        if let Some(graph) = self.graphs.get(&id) {
            return Ok(Arc::clone(graph));
        }
        let graph = Arc::new(AnimationGraph::read(&mut self.map, id).map_err(|e| e.to_string())?);
        self.graphs.insert(id, Arc::clone(&graph));
        Ok(graph)
    }

    pub(crate) fn clip(&mut self, object: &str, name: &str) -> Result<Clip, String> {
        let tag = self.tag(object)?;
        let (definition, model) = object_collision::resolve(&self.tags, tag)?;
        let first = model.and_then(|m| m.animation).ok_or("it has no animations")?.id;
        let piece = preview::object(&mut self.map, &self.tags, &mut self.files, definition, None)?;
        // Its own graph, then those it takes from.
        let (mut next, mut seen) = (vec![first], Vec::new());
        while let Some(id) = next.pop() {
            if id == TagId::NULL || seen.contains(&id) {
                continue;
            }
            seen.push(id);
            let graph = self.graph(id)?;
            let strings = self.map.strings();
            let at = graph.animations.iter().position(|a| a.name.resolve(strings).ok().flatten().is_some_and(|n| n.eq_ignore_ascii_case(name)));
            let Some(at) = at else {
                next.extend(graph.inheritance.iter().map(|i| i.graph.id).chain([graph.parent.id]));
                continue;
            };
            let theirs: Vec<Option<String>> = graph.nodes.iter().map(|n| n.name.resolve(strings).ok().flatten().map(str::to_owned)).collect();
            let nodes = piece.node_names.iter().map(|n| n.as_ref().and_then(|n| theirs.iter().position(|t| t.as_ref() == Some(n)))).collect();
            let anim = &graph.animations[at];
            let resource = graph.read_resource(anim.resource_index as usize, &mut Raw(&mut self.files)).map_err(|e| e.to_string())?;
            let clip = graph.clip_from_shared(at, &resource).map_err(|e| e.to_string())?;
            if clip.is_aim_grid() {
                return Err("it is a grid of ways to aim, not a thing to play".into());
            }
            let path = anim_move::steps(anim, &resource).map(|s| anim_move::path(&s)).map_err(|e| e.to_string())?;
            let frames = usize::try_from(anim.frame_count).unwrap_or(0).max(1);
            let back = usize::try_from(anim.unknown_2e as i16).unwrap_or(0).min(frames - 1);
            return Ok(Clip { clip, nodes, frames, back, overlay: anim.anim_type == AnimationType::Overlay, path });
        }
        Err("no animation of that name".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thing_is_named_with_either_slash() {
        assert_eq!(split("bipd:a/b\\c").unwrap(), (FourCC(*b"bipd"), "a\\b\\c".to_owned()));
        assert!(split("marine").is_err() && split("biped:a").is_err());
    }
}
