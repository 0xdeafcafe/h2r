//! The character picker's pictures (docs/apps/studio/pose-studio.md, "How
//! it works"): each character at rest in Studio light, drawn on a worker
//! and kept on disk ([`ThumbCache`]).
//!
//! The picker asks for the rows it shows ([`App::pose_thumb`]). A few wait
//! at once, so a scroll past a thousand rows draws those it stops on. The
//! worker keeps the map it read last open, since the rows go map by map,
//! and shares the palette's thumbnail renderer. The models of the pieces Place puts
//! down are read the same way ([`super::piece_models`]).

use std::cell::RefCell;
use std::fs::File;
use std::io::BufReader;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use editor_core::MapSource;
use map::{Map, TagId};
use scenario_edit::native_view::preview::{self, Piece};
use tags::object::Context;

use super::App;
use super::map_pack::Picture;
use super::pose_background::STAGE;
use super::tags_side::{Job, Located, Thumb, ThumbCache, ThumbKey};

/// A picture's side in pixels: a picker row's 44 points at a scale of 2.
pub const EDGE: u32 = 88;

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
    /// A store for `source`, its pictures in `<cache dir>/studio/pose-thumbs-auto`
    /// (tests keep theirs in memory).
    fn of(source: Option<PathBuf>) -> Self {
        let cache = if cfg!(test) {
            ThumbCache::default()
        } else {
            ThumbCache::at(agent_proto::cache_dir().join("studio").join("pose-thumbs-auto"))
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

/// What a picture is of: an object, in the variant called that or in its
/// usual one.
#[derive(Clone, Debug)]
struct Of {
    object: TagId,
    variant: Option<String>,
}

impl Of {
    fn address(&self, map: &str) -> String {
        let variant = self.variant.as_deref().map(|v| format!("#{v}")).unwrap_or_default();
        format!("{}/{:08x}{variant}", map.to_ascii_lowercase(), self.object.0)
    }

    /// Its place among a map's pictures. A variant's is the object's with the
    /// name mixed in (FNV-1a), so the usual look keeps the picture it had.
    fn key(&self, checksum: u32) -> ThumbKey {
        let mixed = self.variant.as_ref().map(|v| v.bytes().fold(0x811c_9dc5_u32, |hash, byte| (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)));
        ThumbKey { checksum, tag: self.object.0 ^ mixed.unwrap_or(0) }
    }
}

impl App {
    /// The picture of character `object` of the source's map `map`, asked
    /// of the worker when it is new and the worker has few waiting.
    pub fn pose_thumb(&mut self, map: &str, object: TagId) -> Thumb<'_> {
        self.pose_thumb_in(map, object, None)
    }

    /// [`Self::pose_thumb`] of `object` in `variant` of its model.
    pub(crate) fn pose_thumb_in(&mut self, map: &str, object: TagId, variant: Option<&str>) -> Thumb<'_> {
        let of = Of { object, variant: variant.map(str::to_owned) };
        let source = self.source().map(|s| s.path().to_path_buf());
        if self.pose.thumbs.source != source || self.pose.thumbs.asked >= HELD {
            std::mem::replace(&mut self.pose.thumbs, Thumbs::of(source)).cache.leave();
        }
        self.pose.thumbs.cache.poll();
        let at = of.address(map);
        let new = matches!(self.pose.thumbs.cache.get(&at), Thumb::Unasked);
        if new && self.pose.thumbs.cache.pending() < WAITING {
            let job = self.pose_thumb_job(map, of);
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

    fn pose_thumb_job(&self, map: &str, of: Of) -> Result<Job, String> {
        let source = self.source().ok_or("open a disc or a maps folder first")?;
        let home = Home::of(source, map)?;
        let files = self.source_map_raw_files(map)?;
        Ok(Box::new(move || {
            let checksum = in_map(home, files, |map| Ok(map.header().checksum))?;
            Ok(Located { key: of.key(checksum), render: Box::new(move || draw(&of)) })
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

thread_local! {
    static OPEN: RefCell<Option<OpenMap>> = const { RefCell::new(None) };
}

/// Closes this thread's map.
pub(super) fn let_go() {
    OPEN.take();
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
    model_in(object, None)
}

fn model_in(object: TagId, variant: Option<&str>) -> Result<Piece, String> {
    OPEN.with(|open| {
        let mut open = open.borrow_mut();
        let OpenMap { map, ctx, files, .. } = open.as_mut().ok_or("no map is open")?;
        if ctx.is_none() {
            *ctx = Some(Context::read(map).map_err(|e| format!("the map's tags: {e}"))?);
        }
        preview::object(map, ctx.as_ref().expect("just read"), files, object, variant)
    })
}

/// Character `of` of the map open on this thread, at rest.
fn draw(of: &Of) -> Result<Picture, String> {
    let piece = model_in(of.object, of.variant.as_deref())?;
    let mut picture = OPEN.with(|open| {
        let mut open = open.borrow_mut();
        let OpenMap { map, files, .. } = open.as_mut().ok_or("no map is open")?;
        super::object_pictures::thumbnail(map, files, &piece, false, [EDGE; 2])
    })?;
    // The character picker uses an opaque well behind its thumbnail.
    let clear = STAGE.map(|c| (c * 255.0).round() as u32);
    for [r, g, b, a] in picture.rgba.as_chunks_mut::<4>().0 {
        let alpha = u32::from(*a);
        for (c, background) in [r, g, b].into_iter().zip(clear) {
            *c = ((u32::from(*c) * alpha + background * (255 - alpha) + 127) / 255) as u8;
        }
        *a = 255;
    }
    Ok(picture)
}
