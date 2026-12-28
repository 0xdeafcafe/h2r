//! One background reader per open level. Return every cache hit before
//! asking level-view for the missing pictures, on a connection of our own.
//! The World never waits for a map read, a GPU readback or a cache write.

use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak, mpsc};
use std::time::Duration;

use ::level_view::atlas::{Atlas, SIDE};
use ::level_view::wire::{BspPicture, method};
use agent_proto::{Client, ConnectionShutdown, Endpoint};
use content_hash::{Hasher, Sha256};
use scenario_edit::{MapSource, Session};

use super::LevelView;

type Picture = (usize, bool, Vec<u8>);

#[derive(Default)]
pub struct Cache(Option<Batch>);

struct Batch {
    world: u64,
    sent: Option<(u32, u64)>,
    socket: mpsc::Sender<PathBuf>,
    pictures: mpsc::Receiver<Picture>,
    cancel: Arc<Cancel>,
}

impl std::fmt::Debug for Cache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Cache").field("world", &self.0.as_ref().map(|b| b.world)).finish()
    }
}

// Only Batch owns this. Closing its channel wakes an idle worker and
// dropping the shutdown handle here interrupts an in-flight call.
#[derive(Default)]
struct Cancel(Mutex<Option<ConnectionShutdown>>);

impl Drop for Cancel {
    fn drop(&mut self) {
        if let Ok(Some(socket)) = self.0.get_mut().map(Option::take) {
            let _ = socket.shutdown();
        }
    }
}

impl Cache {
    /// Completed (BSP, overhead, RGBA) pictures for this open only.
    pub fn step(&mut self, view: &LevelView, session: &Session, atlas: &Atlas) -> Vec<Picture> {
        let world = session.world_rev();
        if self.0.as_ref().is_some_and(|b| b.world != world) {
            self.0 = None;
        }
        if self.0.is_none() && !atlas.parts.is_empty()
            && let (Some(source), Some(name)) = (session.source(), session.map_name())
        {
            let (socket, endpoints) = mpsc::channel();
            let (done, pictures) = mpsc::channel();
            let batch = Batch { world, sent: None, socket, pictures, cancel: Arc::default() };
            let cancel = Arc::downgrade(&batch.cancel);
            let source = source.clone();
            let requests = requests(name, atlas);
            let _ = std::thread::Builder::new().name("BSP pictures".into()).spawn(move || {
                draw(source, requests, endpoints, done, cancel);
            });
            self.0 = Some(batch);
        }
        let Some(batch) = &mut self.0 else { return Vec::new() };
        let status = &view.said.status;
        let open = (view.starts, status.serial);
        if batch.sent != Some(open) && view.whole(world)
            && status.state == super::State::Ready
            && status.shown == Some(status.serial)
            && status.whole_ms.is_some()
            && let Some(process) = &view.process
        {
            batch.sent = Some(open);
            let _ = batch.socket.send(process.socket.clone());
        }
        batch.pictures.try_iter().collect()
    }
}

fn requests(name: &str, atlas: &Atlas) -> Vec<BspPicture> {
    let [x, y] = atlas.centre;
    let mut out = Vec::new();
    for overhead in [true, false] {
        for (bsp, part) in atlas.parts.iter().enumerate() {
            out.push(BspPicture {
                name: name.to_owned(),
                bsp,
                eye: part.eye,
                forward: part.forward,
                overhead: overhead.then_some([x, y, atlas.span, part.cut]),
            });
        }
    }
    out
}

/// The store knows its image's SHA-256. A resolved package can override
/// that image. Hash just the map when it is a region of a disc.
fn level_hash(source: &MapSource, cancel: &Weak<Cancel>) -> Option<Sha256> {
    if source.bytes.is_none() && let Some(hash) = source.store_hash().and_then(|s| s.parse().ok()) {
        return Some(hash);
    }
    let (mut reader, offset, mut left) = source.reader_region().ok()?;
    reader.seek(SeekFrom::Start(offset)).ok()?;
    let mut hasher = Hasher::default();
    let mut buf = vec![0; 256 * 1024];
    while left != 0 {
        cancel.upgrade()?;
        let n = left.min(buf.len() as u64) as usize;
        reader.read_exact(&mut buf[..n]).ok()?;
        hasher.update(&buf[..n]);
        left -= n as u64;
    }
    Some(hasher.finish())
}

fn save(path: &Path, rgba: &[u8]) -> std::io::Result<()> {
    let dir = path.parent().unwrap();
    std::fs::create_dir_all(dir)?;
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    temp.write_all(rgba)?;
    temp.persist(path)?;
    Ok(())
}

fn size(overhead: bool) -> usize {
    if overhead { SIDE * SIDE * 4 } else { 192 * 108 * 4 }
}

fn draw(
    source: MapSource,
    requests: Vec<BspPicture>,
    endpoints: mpsc::Receiver<PathBuf>,
    done: mpsc::Sender<Picture>,
    cancel: Weak<Cancel>,
) {
    let dir = level_hash(&source, &cancel).map(|hash| {
        agent_proto::cache_dir().join("studio/bsp-pictures/v1").join(hash.to_string())
    });
    drop(source);
    let mut missing = Vec::new();
    for request in requests {
        if cancel.strong_count() == 0 { return }
        let overhead = request.overhead.is_some();
        let kind = if overhead { "map" } else { "eye" };
        let path = dir.as_ref().map(|d| d.join(format!("{}-{kind}.rgba", request.bsp)));
        if let Some(bytes) = path.as_ref().and_then(|p| std::fs::read(p).ok()).filter(|b| b.len() == size(overhead)) {
            if done.send((request.bsp, overhead, bytes)).is_err() { return }
        } else {
            missing.push((request, path));
        }
    }

    // Only a new renderer or reload gets a second try. A level without a renderer
    // keeps its floor shapes without polling or opening another process.
    while !missing.is_empty() {
        let Ok(socket) = endpoints.recv() else { return };
        let Ok(mut client) = Client::connect_to(&Endpoint::Unix(socket)) else { continue };
        if client.set_timeout(Some(Duration::from_secs(30))).is_err() { continue }
        if let Some(cancel) = cancel.upgrade() {
            *cancel.0.lock().unwrap() = client.shutdown_handle().ok();
        } else {
            return;
        }
        missing.retain(|(request, path)| {
            if cancel.strong_count() == 0 { return false }
            let overhead = request.overhead.is_some();
            let Ok(reply) = client.call(method::BSP_PICTURE, serde_json::json!(request)) else { return true };
            let Some(rgba) = reply["rgba"].as_str().filter(|s| s.len() == size(overhead) * 2)
                .and_then(agent_proto::raw::from_hex) else { return true };
            if let Some(path) = path {
                let _ = save(path, &rgba);
            }
            let _ = done.send((request.bsp, overhead, rgba));
            false
        });
        if let Some(cancel) = cancel.upgrade() {
            *cancel.0.lock().unwrap() = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ::level_view::atlas::Part;

    #[test]
    fn level_key_covers_only_the_map_and_prefers_resolved_package_bytes() {
        let mut disc = tempfile::NamedTempFile::new().unwrap();
        disc.write_all(b"beforeMAPafter").unwrap();
        let mut source = MapSource::region(disc.path(), Some((6, 3)));
        let owner = Arc::new(Cancel::default());
        let cancel = Arc::downgrade(&owner);
        assert_eq!(level_hash(&source, &cancel), Some(Sha256::of(b"MAP")));
        source.bytes = Some(Arc::from(&b"package"[..]));
        assert_eq!(level_hash(&source, &cancel), Some(Sha256::of(b"package")));
        drop(owner);
        assert_eq!(level_hash(&source, &cancel), None);
    }

    #[test]
    fn map_layers_share_a_frame_but_use_each_bsps_roof_cut_and_camera() {
        let first = Part { cut: 2., forward: [1., 0., 0.], ..Part::default() };
        let second = Part { cut: 12., eye: [3., 4., 11.], forward: [0., 1., 0.], ..Part::default() };
        let atlas = Atlas { centre: [1., 2.], span: 40., parts: vec![first, second] };
        let pictures = requests("yard", &atlas);
        assert_eq!(pictures.len(), 4);
        assert_eq!(pictures[0].overhead, Some([1., 2., 40., 2.]));
        assert_eq!(pictures[1].overhead, Some([1., 2., 40., 12.]));
        assert_eq!(pictures[2].overhead, None);
        assert_eq!(pictures[3].overhead, None);
        assert_eq!(pictures[3].bsp, 1);
        assert_eq!(pictures[3].eye, [3., 4., 11.]);
        assert_eq!(pictures[3].forward, [0., 1., 0.]);
        assert!(pictures.iter().all(|p| p.check().is_ok()));
    }
}
