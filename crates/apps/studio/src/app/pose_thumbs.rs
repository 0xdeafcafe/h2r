//! The character picker's pictures (docs/apps/studio/pose-studio.md, "How
//! it works"): each character at rest, three-quarter, drawn by the native
//! preview on a worker and kept on disk ([`ThumbCache`]).
//!
//! The picker asks for the rows it shows ([`App::pose_thumb`]). A few wait
//! at once, so a scroll past a thousand rows draws those it stops on. The
//! worker keeps the map it read last open, since the rows go map by map,
//! and a graphics device of its own. The models of the pieces Place puts
//! down are read the same way ([`super::piece_models`]).

use std::cell::RefCell;
use std::fs::File;
use std::io::BufReader;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use editor_core::MapSource;
use map::{Map, TagId};
use scenario_edit::native_view::preview::{self, Matrix, Piece};
use tags::object::Context;

use super::App;
use super::map_pack::Picture;
use super::pose::Angle;
use super::pose_background::STAGE;
use super::tags_side::{Job, Located, Thumb, ThumbCache, ThumbKey};

/// A picture's side in pixels: a picker row's 44 points at a scale of 2.
pub const EDGE: u32 = 88;

/// How much of the picture's half-height a character fills.
const FILL: f32 = 0.92;

/// Pictures the worker has waiting at once.
const WAITING: usize = 4;

/// Pictures held before the store starts again (they are on disk).
const HELD: usize = 1024;

/// The pictures of one source's characters.
#[derive(Default)]
pub struct Thumbs {
    source: Option<PathBuf>,
    asked: usize,
    cache: ThumbCache,
}

impl Thumbs {
    /// A store for `source`, its pictures in `<cache dir>/studio/pose-thumbs`
    /// (tests keep theirs in memory).
    fn of(source: Option<PathBuf>) -> Self {
        let cache = if cfg!(test) {
            ThumbCache::default()
        } else {
            ThumbCache::at(agent_proto::cache_dir().join("studio").join("pose-thumbs"))
        };
        Self { source, asked: 0, cache }
    }
}

impl Thumbs {
    /// Whether the worker has pictures to draw.
    pub fn waiting(&self) -> bool {
        self.cache.pending() > 0
    }
}

fn address(map: &str, object: TagId) -> String {
    format!("{}/{:08x}", map.to_ascii_lowercase(), object.0)
}

impl App {
    /// The picture of character `object` of the source's map `map`, asked
    /// of the worker when it is new and the worker has few waiting.
    pub fn pose_thumb(&mut self, map: &str, object: TagId) -> Thumb<'_> {
        let source = self.source().map(|s| s.path().to_path_buf());
        if self.pose.thumbs.source != source || self.pose.thumbs.asked >= HELD {
            self.pose.thumbs = Thumbs::of(source);
        }
        self.pose.thumbs.cache.poll();
        let at = address(map, object);
        let new = matches!(self.pose.thumbs.cache.get(&at), Thumb::Unasked);
        if new && self.pose.thumbs.cache.pending() < WAITING {
            let job = self.pose_thumb_job(map, object);
            let thumbs = &mut self.pose.thumbs;
            thumbs.asked += 1;
            match job {
                Ok(job) => thumbs.cache.request(&at, job),
                Err(why) => thumbs.cache.fail(&at, &why),
            }
        }
        self.pose.thumbs.cache.get(&at)
    }

    /// [`Self::pose_thumb`], waiting up to `timeout` for it.
    pub fn pose_thumb_wait(&mut self, map: &str, object: TagId, timeout: Duration) -> Thumb<'_> {
        let end = std::time::Instant::now() + timeout;
        while matches!(self.pose_thumb(map, object), Thumb::Unasked | Thumb::Pending) {
            let left = end.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                break;
            }
            self.pose.thumbs.cache.wait(left);
            std::thread::sleep(Duration::from_millis(5));
        }
        self.pose_thumb(map, object)
    }

    fn pose_thumb_job(&self, map: &str, object: TagId) -> Result<Job, String> {
        let source = self.source().ok_or("open a disc or a maps folder first")?;
        let home = Home::of(source, map)?;
        let files = self.source_map_raw_files(map)?;
        Ok(Box::new(move || {
            let checksum = in_map(home, files, |map| Ok(map.header().checksum))?;
            Ok(Located { key: ThumbKey { checksum, tag: object.0 }, render: Box::new(move || draw(object)) })
        }))
    }
}

/// Where a map's bytes are, and when they last changed.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Home {
    path: PathBuf,
    region: Option<(u64, u64)>,
    changed: Option<SystemTime>,
}

impl Home {
    /// Map `map` of `source`.
    pub(super) fn of(source: &MapSource, map: &str) -> Result<Self, String> {
        let (path, region) = source.location(map).map_err(|e| format!("{e:#}"))?;
        let changed = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        Ok(Self { path, region, changed })
    }
}

/// The map the worker read last.
struct OpenMap {
    home: Home,
    map: Map<BufReader<File>>,
    /// Its tags, read for the first picture that is not on disk.
    ctx: Option<Context>,
    files: assets::ResourceFiles,
}

impl OpenMap {
    fn read(home: Home, files: assets::ResourceFiles) -> Result<Self, String> {
        let file = File::open(&home.path).map_err(|e| format!("{}: {e}", home.path.display()))?;
        let reader = BufReader::new(file);
        let map = match home.region {
            Some((base, len)) => Map::from_region(reader, base, len),
            None => Map::from_reader(reader),
        }
        .map_err(|e| e.to_string())?;
        Ok(Self { home, map, ctx: None, files })
    }
}

type Device = (mem_watch::gpu::DeviceRegistration, gfx::GfxContext);

thread_local! {
    /// The worker's map and its device, or why there is none.
    static OPEN: RefCell<Option<OpenMap>> = const { RefCell::new(None) };
    static GPU: RefCell<Option<Result<Device, String>>> = const { RefCell::new(None) };
}

/// Closes the map and the device this thread holds.
pub(super) fn let_go() {
    GPU.with(|gpu| gpu.borrow_mut().take());
    OPEN.with(|open| open.borrow_mut().take());
}

/// `f` of the map at `home`, which stays open on this thread until another
/// is asked for.
pub(super) fn in_map<T>(home: Home, files: assets::ResourceFiles, f: impl FnOnce(&Map<BufReader<File>>) -> Result<T, String>) -> Result<T, String> {
    OPEN.with(|open| {
        let mut open = open.borrow_mut();
        if open.as_ref().is_none_or(|o| o.home != home) {
            *open = None;
            *open = Some(OpenMap::read(home, files)?);
        }
        f(&open.as_ref().expect("just opened").map)
    })
}

/// Object `object` of the map open on this thread, as it is drawn.
pub(super) fn model(object: TagId) -> Result<Piece, String> {
    OPEN.with(|open| {
        let mut open = open.borrow_mut();
        let OpenMap { map, ctx, files, .. } = open.as_mut().ok_or("no map is open")?;
        if ctx.is_none() {
            *ctx = Some(Context::read(map).map_err(|e| format!("the map's tags: {e}"))?);
        }
        preview::object(map, ctx.as_ref().expect("just read"), files, object, None)
    })
}

/// Character `object` of the map open on this thread, at rest.
fn draw(object: TagId) -> Result<Picture, String> {
    let piece = model(object)?;
    let bounds = piece.bounds().ok_or("its model has no vertices")?;
    GPU.with(|gpu| {
        let mut gpu = gpu.borrow_mut();
        let made = gpu.get_or_insert_with(|| {
            gfx::GfxContext::headless().map(|g| (g.watch_resources(), g)).map_err(|e| format!("no renderer here: {e}"))
        });
        let (_, ctx) = made.as_ref().map_err(Clone::clone)?;
        // Drawn at twice the side and averaged down.
        let size = [EDGE * 2; 2];
        let (yaw, pitch) = Angle::ThreeQuarter.yaw_pitch();
        let camera = preview::framing_fill(bounds, yaw, pitch, size, FILL);
        let clear = STAGE.map(f64::from);
        let texture = preview::render(&ctx.device, &ctx.queue, &[(&piece, Matrix::IDENTITY)], &camera, size, clear, true);
        let rgba = crate::headless::read_texture(&ctx.device, &ctx.queue, &texture).map_err(|e| format!("{e:#}"))?;
        if preview::covered(&rgba, clear) == 0 {
            return Err("nothing of its model draws".to_owned());
        }
        Ok(halve(&rgba, texture.width(), texture.height()))
    })
}

/// `rgba` at half its size, each pixel the mean of four, opaque.
fn halve(rgba: &[u8], width: u32, height: u32) -> Picture {
    let (w, h) = (width / 2, height / 2);
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            for k in 0..3 {
                let at = |dx: u32, dy: u32| u32::from(rgba[(((y * 2 + dy) * width + x * 2 + dx) * 4 + k) as usize]);
                out.push(((at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1) + 2) / 4) as u8);
            }
            out.push(255);
        }
    }
    Picture { width: w, height: h, rgba: out }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halving_averages_each_four_pixels() {
        let row = |v: [u8; 4]| v.into_iter().flat_map(|v| [v, 0, 10, 0]).collect::<Vec<u8>>();
        let rgba = [row([0, 100, 8, 8]), row([100, 200, 8, 8])].concat();
        let half = halve(&rgba, 4, 2);
        assert_eq!((half.width, half.height), (2, 1));
        assert_eq!(half.rgba, [100, 0, 10, 255, 8, 0, 10, 255]);
    }
}
