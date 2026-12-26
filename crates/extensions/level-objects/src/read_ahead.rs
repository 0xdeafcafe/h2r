//! A host's object models read on several threads, ahead of their upload.
//!
//! ```text
//!  readers   render model n, n+1, ... : geometry, materials, cutouts
//!               │ sources ─> Prewarm: the programs' modules, side by side
//!               │ stage textures, uploaded once between them
//!               ▼
//!  loader    uploads the definitions in their own order
//! ```
//!
//! Each reader opens the map for itself; the metadata is shared. The uploads
//! are those of a load that reads each model as it uploads it.

use std::sync::mpsc;

use native_render::object_program_gpu::StageTextures;
use native_render::shader_cache::{self, Prewarm};
use native_render::stage_images::SharedDecodes;

use super::*;

/// Opens the map again, for one reader.
pub type Reopen<'a> = &'a (dyn Fn() -> Result<(NativeMap, assets::ResourceFiles), String> + Sync);

/// A render model, and its materials' alpha tests when it was read.
type Read = (ReadModel, Option<ModelCutouts>);

/// What the readers share.
pub(crate) struct Shared {
    modes: Mutex<std::vec::IntoIter<TagId>>,
    prewarm: Mutex<Prewarm>,
    textures: StageTextures,
    decodes: Arc<SharedDecodes>,
    readers: usize,
}

impl Shared {
    /// Readers for the render models `modes`; `None` where one thread reads
    /// them as fast, or the machine has no thread to spare.
    pub(crate) fn new(modes: Vec<TagId>, device: &wgpu::Device) -> Option<Self> {
        let threads = shader_cache::threads();
        let readers = threads.min(modes.len());
        (readers > 1).then(|| Self {
            modes: Mutex::new(modes.into_iter()),
            prewarm: Mutex::new(Prewarm::start(device, "native object program", threads)),
            textures: StageTextures::default(),
            decodes: Arc::default(),
            readers,
        })
    }

    fn next(&self) -> Option<TagId> {
        self.modes.lock().unwrap_or_else(|e| e.into_inner()).next()
    }

    /// Reads models until none is left or the loader has gone; the stage
    /// palettes the decodes used.
    fn run(
        &self, mut o: Opened, (device, queue): (&wgpu::Device, &wgpu::Queue), send: &mpsc::SyncSender<(TagId, Read)>,
    ) -> StagePalettes {
        o.decoder.share(Arc::clone(&self.decodes));
        while let Some(mode) = self.next() {
            let mut read = load_model(&mut o, mode).map_err(|e| e.to_string());
            let mut cutouts = None;
            if let Ok((cpu, _, geometry)) = &mut read {
                cpu.lit.prewarm(device, &mut self.prewarm.lock().unwrap_or_else(|e| e.into_inner()));
                cpu.lit.upload_textures(device, queue, &self.textures);
                cutouts = Some(caster_cutouts(&mut o, geometry));
            }
            if send.send((mode, (read, cutouts))).is_err() {
                break;
            }
        }
        o.decoder.used().clone()
    }
}

/// The models the readers have sent, for the loader.
pub(crate) struct ReadAhead<'scope> {
    receive: mpsc::Receiver<(TagId, Read)>,
    read: HashMap<TagId, Read>,
    /// The models the loader has asked for.
    asked: HashSet<TagId>,
    readers: Vec<std::thread::ScopedJoinHandle<'scope, Option<StagePalettes>>>,
}

impl<'scope> ReadAhead<'scope> {
    /// Starts the readers of `shared` over the map `o` is open on, each with
    /// its own handle from `again`.
    pub(crate) fn start<'env>(
        threads: &'scope std::thread::Scope<'scope, 'env>, shared: &'env Shared, again: Reopen<'env>, o: &Opened,
        device: (&'env wgpu::Device, &'env wgpu::Queue),
    ) -> Self {
        let (send, receive) = mpsc::sync_channel(shared.readers * 2);
        let readers = (0..shared.readers).filter_map(|n| {
            let send = send.clone();
            let (ctx, palettes, formats) = (o.ctx.clone(), o.decoder.palettes().clone(), o.formats.clone());
            let (live_cubes, seams) = (o.live_cubes, o.seams);
            std::thread::Builder::new().name(format!("object models {n}")).spawn_scoped(threads, move || {
                background::load_current();
                match again() {
                    Ok((map, files)) => {
                        let o = opened_with(map, files, ctx, palettes, formats, live_cubes, seams);
                        Some(shared.run(o, device, &send))
                    }
                    Err(why) => {
                        logging::warn!(target: "native_objects", "an object model reader did not open the map: {why}");
                        None
                    }
                }
            }).ok()
        }).collect();
        Self { receive, read: HashMap::new(), asked: HashSet::new(), readers }
    }

    /// `mode`'s model, once a reader has it. `None` when none will, so the
    /// loader reads it itself, and at every ask after the first.
    pub(crate) fn take(&mut self, mode: TagId) -> Option<Read> {
        if !self.asked.insert(mode) {
            return None;
        }
        loop {
            if let Some(read) = self.read.remove(&mode) {
                return Some(read);
            }
            let (sent, read) = self.receive.recv().ok()?;
            self.read.insert(sent, read);
        }
    }

    /// Ends the readers; the stage palettes `used` and theirs.
    pub(crate) fn finish(self, mut used: StagePalettes) -> StagePalettes {
        // A reader waiting to send sees the channel close and ends.
        drop(self.receive);
        for reader in self.readers {
            match reader.join() {
                Ok(Some(theirs)) => merge_used_palettes(&mut used, theirs),
                Ok(None) => {}
                Err(_) => logging::warn!(target: "native_objects", "an object model reader panicked; the models it left were read at their upload"),
            }
        }
        used
    }
}

/// Adds to `into` each stage palette `from` used that `into` did not: the
/// loader's and a reader's decoders start from the same palettes, so the
/// load's models hold while every palette either used still does.
pub fn merge_used_palettes(into: &mut StagePalettes, from: StagePalettes) {
    for (mine, theirs) in into.iter_mut().zip(from) {
        if mine.is_none() {
            *mine = theirs;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refused(why: &str) -> Read {
        (Err(why.into()), None)
    }

    fn fed(capacity: usize) -> (mpsc::SyncSender<(TagId, Read)>, ReadAhead<'static>) {
        let (send, receive) = mpsc::sync_channel(capacity);
        (send, ReadAhead { receive, read: HashMap::new(), asked: HashSet::new(), readers: Vec::new() })
    }

    fn why(read: Option<Read>) -> Option<String> {
        read.and_then(|(model, _)| model.err())
    }

    /// The loader takes each model when it comes to it, whatever order the
    /// readers finished them in.
    #[test]
    fn a_model_read_early_waits_for_its_turn() {
        let (send, mut ahead) = fed(3);
        for (mode, text) in [(3, "third"), (1, "first"), (2, "second")] {
            send.send((TagId(mode), refused(text))).unwrap();
        }
        assert_eq!(why(ahead.take(TagId(1))).as_deref(), Some("first"));
        assert_eq!(why(ahead.take(TagId(2))).as_deref(), Some("second"));
        assert_eq!(why(ahead.take(TagId(3))).as_deref(), Some("third"));
    }

    /// Two definitions share a render model: the second does not wait for a
    /// model that has been handed over, though the readers go on.
    #[test]
    fn a_model_is_handed_over_once() {
        let (send, mut ahead) = fed(1);
        send.send((TagId(1), refused("first"))).unwrap();
        assert!(ahead.take(TagId(1)).is_some());
        assert!(ahead.take(TagId(1)).is_none());
        drop(send);
    }

    /// A model no reader sent is the loader's to read, not a wait for ever.
    #[test]
    fn a_model_no_reader_sends_is_left_to_the_loader() {
        let (send, mut ahead) = fed(1);
        send.send((TagId(1), refused("first"))).unwrap();
        drop(send);
        assert!(ahead.take(TagId(2)).is_none());
        assert_eq!(why(ahead.take(TagId(1))).as_deref(), Some("first"));
    }

    /// The load's models hold while every stage palette either decoder
    /// expanded through still does.
    #[test]
    fn the_readers_used_palettes_join_the_loaders() {
        let mut mine: StagePalettes = [Some(vec![1]), None, None, Some(vec![4])];
        merge_used_palettes(&mut mine, [Some(vec![9]), Some(vec![2]), None, None]);
        assert_eq!(mine, [Some(vec![1]), Some(vec![2]), None, Some(vec![4])]);
    }
}
