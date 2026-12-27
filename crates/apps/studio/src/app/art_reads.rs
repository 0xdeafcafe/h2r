//! What the art screens (Material, Effect, Picture) draw from the shown map:
//! pictures and models, each read on a worker so the window never waits on
//! the disc. A screen asks for one each frame until it is in, and has it
//! once: it keeps what it made of it on the device. Everywhere but the
//! window reads run inline ([`App::aside`]).

#[cfg(feature = "native")]
use std::sync::Arc;
use std::sync::mpsc::{self, TryRecvError};

use map::TagId;
use native_render::gpu::Image;
#[cfg(feature = "native")]
use game_render::native_objects_glue::host::LightRules;
#[cfg(feature = "native")]
use scenario_edit::native_view::preview::Piece;
#[cfg(feature = "native")]
use tags::object::Context;
use scenario_edit::native_view::preview::{self, MaterialPreview, Matrix, Setting, Shape};
use tags_material::ShaderLibrary;

#[cfg(feature = "native")]
use super::bitmap_preview::{Skin, Users};
#[cfg(feature = "native")]
use super::fx::render;
use super::graph_picture::{self, Mesh};
use super::shader::{self, ShaderRead};
use super::{App, shader_users, tag_api};

/// A shape is lit as an object of this kind is (`obje +0`): one that only
/// stands there.
#[cfg(feature = "native")]
pub(super) const SCENERY: u8 = 6;

/// Reads in flight at once: a material names eight pictures.
const AT_ONCE: usize = 4;

pub(crate) type Got<V> = Result<V, String>;

/// Reads of one kind, by what they are of.
pub(crate) struct Reads<K, V> {
    pending: Vec<(K, mpsc::Receiver<Got<V>>)>,
}

impl<K, V> Default for Reads<K, V> {
    fn default() -> Self {
        Self {
            pending: Vec::new(),
        }
    }
}

impl<K: Clone + PartialEq, V: Send + 'static> Reads<K, V> {
    #[cfg(test)]
    fn busy(&self) -> bool {
        !self.pending.is_empty()
    }

    /// The read of `key` once it is in. Started when it is not under way and
    /// there is room, by what `job` makes. Inline unless `aside`.
    fn get<J>(
        &mut self,
        key: &K,
        aside: bool,
        job: impl FnOnce() -> Result<J, String>,
    ) -> Option<Got<V>>
    where
        J: FnOnce() -> Got<V> + Send + 'static,
    {
        if let Some(i) = self.pending.iter().position(|(k, _)| k == key) {
            let got = match self.pending[i].1.try_recv() {
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => Err("the read stopped".to_owned()),
                Ok(got) => got,
            };
            self.pending.remove(i);
            return Some(got);
        }
        if aside && self.pending.len() >= AT_ONCE {
            // One that is in and that nobody came for makes room: what
            // asked for it is gone.
            let left = |(_, rx): &(K, mpsc::Receiver<Got<V>>)| {
                !matches!(rx.try_recv(), Err(TryRecvError::Empty))
            };
            let i = self.pending.iter().position(left)?;
            self.pending.remove(i);
        }
        let job = match job() {
            Ok(job) => job,
            Err(why) => return Some(Err(why)),
        };
        if !aside {
            return Some(job());
        }
        let (tx, rx) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("studio-art".into())
            .spawn(move || {
                let _ = tx.send(job());
                // The window takes it on its next turn.
                #[cfg(all(feature = "native", any(unix, windows)))]
                crate::api::server::wake();
            });
        match spawned {
            Ok(_) => {
                self.pending.push((key.clone(), rx));
                None
            }
            Err(e) => Some(Err(format!("a read could not start: {e}"))),
        }
    }
}

/// Which map reads are of: the open level's count of what it opened, and the
/// map browsed instead of it.
pub(crate) type MapKey = (u64, Option<String>);

/// A material of the disc, ready to draw on a shape, with what its tag
/// says: one can read where the other does not.
pub(crate) struct DiscLook {
    pub drawn: Got<MaterialPreview>,
    pub read: Got<ShaderRead>,
}

/// An object an effect is fired from: where its markers are, and its box.
#[cfg(feature = "native")]
pub(crate) struct Thing {
    pub markers: Vec<(String, Matrix)>,
    pub bounds: Option<([f32; 3], [f32; 3])>,
}

/// Which look: the shader, the count of the document's changes, the shape,
/// the light.
pub(crate) type LookKey = (TagId, u64, Shape, LightKey);

/// The floor a material's light is from ([`App::light_key`]).
pub(crate) type LightKey = [u32; 9];

/// The art screens' reads.
#[derive(Default)]
pub(crate) struct ArtReads {
    of: MapKey,
    images: Reads<String, Image>,
    meshes: Reads<TagId, Mesh>,
    looks: Reads<LookKey, DiscLook>,
    #[cfg(feature = "native")]
    systems: Reads<(TagId, u64), render::System>,
    #[cfg(feature = "native")]
    things: Reads<TagId, Thing>,
    pub(super) users: Reads<(), shader_users::Graph>,
    /// Who draws a bitmap, and the models they are, for its preview.
    #[cfg(feature = "native")]
    pub(super) bitmap_users: Reads<String, Users>,
    #[cfg(feature = "native")]
    pub(super) pieces: Reads<String, Piece>,
    #[cfg(feature = "native")]
    pub(super) skins: Reads<(String, [u32; 2]), Arc<Skin>>,
}

impl App {
    /// The map the art screens read from: what one keeps is of this map.
    #[cfg(feature = "native")]
    pub(crate) fn art_map(&self) -> MapKey {
        (self.session.world_rev(), self.browsing().map(str::to_owned))
    }

    /// The read of `key` once it is in, of the kind `of` names. `job` makes
    /// the read, which runs on a worker.
    pub(super) fn art_read<K, V, J>(
        &mut self,
        key: &K,
        of: fn(&mut ArtReads) -> &mut Reads<K, V>,
        job: impl FnOnce(&Self) -> Result<J, String>,
    ) -> Option<Got<V>>
    where
        K: Clone + PartialEq,
        V: Send + 'static,
        J: FnOnce() -> Got<V> + Send + 'static,
    {
        let map = self.art_map();
        if self.art_reads.of != map {
            self.art_reads = ArtReads {
                of: map,
                ..ArtReads::default()
            };
        }
        let aside = self.aside();
        let mut reads = std::mem::take(of(&mut self.art_reads));
        let got = reads.get(key, aside, || job(self));
        *of(&mut self.art_reads) = reads;
        got
    }

}

/// The browser's are `app/browser/art.rs`'s.
#[cfg(feature = "native")]
impl App {
    /// The bitmap at `path`, its first image, once it is read.
    pub(crate) fn art_image(&mut self, path: &str) -> Option<Got<Image>> {
        self.art_read(
            &path.to_owned(),
            |art| &mut art.images,
            |app| {
                let id = tag_api::find_tag(app.shown_tags(), &format!("bitm:{path}"))
                    .ok_or_else(|| format!("this map has no picture {path}"))?;
                let map = app
                    .shown_map()
                    .map_err(|e| format!("{e}: a picture is a bitmap of the open map"))?;
                let path = path.to_owned();
                Ok(move || {
                    let (mut map, mut files) = map.open()?;
                    graph_picture::read_image(&mut map, &mut files, id)
                        .ok_or_else(|| format!("{path} did not decode"))
                })
            },
        )
    }

    /// The model of `object` once it is read.
    pub(crate) fn art_mesh(&mut self, object: TagId) -> Option<Got<Mesh>> {
        self.art_read(
            &object,
            |art| &mut art.meshes,
            |app| {
                let map = app.shown_map()?;
                Ok(move || {
                    let (mut map, mut files) = map.open()?;
                    graph_picture::read_mesh(&mut map, &mut files, object)
                })
            },
        )
    }

    /// The particle `key.0` as the game's own draw takes it, with its
    /// edits at the document's count `key.1`, once it is read.
    pub(crate) fn art_system(&mut self, key: &(TagId, u64)) -> Option<Got<render::System>> {
        let particle = key.0;
        self.art_read(
            key,
            |art| &mut art.systems,
            |app| {
                let map = app.shown_map()?;
                Ok(move || {
                    let (mut map, mut files) = map.open()?;
                    render::build(&mut map, &mut files, particle)
                })
            },
        )
    }

    /// Where the markers of `object` are, once it is read.
    pub(crate) fn art_thing(&mut self, object: TagId) -> Option<Got<Thing>> {
        self.art_read(
            &object,
            |art| &mut art.things,
            |app| {
                let map = app.shown_map()?;
                Ok(move || {
                    let (mut map, mut files) = map.open()?;
                    let ctx = tags::object::Context::read(&mut map).map_err(|e| e.to_string())?;
                    let piece = preview::object(&mut map, &ctx, &mut files, object, None)?;
                    let markers = preview::markers(&ctx, piece.mode)?;
                    let at = |m: &preview::ModelMarker| {
                        (m.name.clone(), preview::marker_frame(&piece, m))
                    };
                    Ok(Thing {
                        markers: markers.iter().map(at).collect(),
                        bounds: piece.bounds(),
                    })
                })
            },
        )
    }

    /// The disc's material `shader` on `shape` in the level's light, with
    /// its unsaved edits, once it is read.
    pub(crate) fn art_look(&mut self, key: &LookKey) -> Option<Got<DiscLook>> {
        let (shader, _, shape, _) = *key;
        self.follow_object_lights();
        self.art_read(
            key,
            |art| &mut art.looks,
            |app| {
                let map = app.shown_map()?;
                let palette = app.session.scene_palette.clone();
                let read_only = app.shown_tags().refusal(shader).map(str::to_owned);
                let floor = app.object_light().floor;
                Ok(move || {
                    let (mut map, mut files) = map.open()?;
                    let rules = Context::read(&mut map).map_err(|e| e.to_string());
                    let rules = rules.and_then(|tags| LightRules::of(&mut map, &tags)).unwrap_or_default();
                    let light = super::object_picture::shape_light(&rules.over(&floor, SCENERY));
                    let read = ShaderLibrary::read(&mut map)
                        .map_err(|e| e.to_string())
                        .and_then(|mut lib| shader::read_from(&mut lib, shader))
                        .map(|read| ShaderRead { read_only, ..read });
                    let setting = Setting {
                        shape,
                        light: Some(light),
                        ..Setting::default()
                    };
                    let palette = palette.as_ref();
                    let drawn =
                        preview::material_in(&mut map, &mut files, shader, setting, palette);
                    Ok(DiscLook { drawn, read })
                })
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(reads: &mut Reads<u32, u32>, key: u32, aside: bool) -> Option<Got<u32>> {
        reads.get(&key, aside, || Ok(move || Ok(key * 2)))
    }

    #[test]
    fn a_read_runs_inline_or_lands_later_and_is_given_once() {
        let mut reads = Reads::default();
        assert_eq!(read(&mut reads, 4, false), Some(Ok(8)));
        assert!(!reads.busy());
        assert_eq!(read(&mut reads, 5, true), None);
        assert!(reads.busy());
        let start = std::time::Instant::now();
        let got = loop {
            if let Some(got) = read(&mut reads, 5, true) {
                break got;
            }
            assert!(start.elapsed().as_secs() < 10, "it lands");
            std::thread::yield_now();
        };
        assert_eq!((got, reads.busy()), (Ok(10), false));
    }

    #[test]
    fn a_read_that_cannot_start_says_why_and_only_so_many_run() {
        let mut reads: Reads<u32, u32> = Reads::default();
        let none = || Err::<fn() -> Got<u32>, _>("no map".to_owned());
        assert_eq!(reads.get(&1, true, none), Some(Err("no map".into())));
        let (hold, held) = mpsc::channel::<()>();
        let held = std::sync::Arc::new(std::sync::Mutex::new(held));
        for key in 0..=AT_ONCE as u32 {
            let held = held.clone();
            let job = move || {
                let _ = held.lock().map(|h| h.recv());
                Ok(key)
            };
            assert_eq!(reads.get(&key, true, || Ok(job)), None);
        }
        assert_eq!(reads.pending.len(), AT_ONCE);
        drop(hold);
        // Those are in and nobody comes for them: another one still starts.
        let start = std::time::Instant::now();
        while read(&mut reads, 99, true).is_none() {
            assert!(start.elapsed().as_secs() < 10, "it lands");
            std::thread::yield_now();
        }
    }
}
