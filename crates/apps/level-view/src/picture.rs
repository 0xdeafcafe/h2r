//! `render.picture` for the frames this process draws: the game's
//! transports and rules (docs/extensions/agent/agent-api.md, "Picture
//! feed"), published by the draw loop itself.
//!
//! ```text
//!  Frame (own texture) ─┬─ surface: a GPU copy into the free one of three
//!                       └─ ring: read back once, scaled to each width
//! ```
//!
//! A picture whose newest frame stays unread for [`IDLE_AFTER`] is asleep:
//! it gets no frames, and with every picture asleep the level is not drawn.
//! Another level wakes each one until it has a frame of it
//! ([`Pictures::wait_for`]): a client that looks away while a level opens
//! finds its picture when it looks again.
//! A frame's `tick` is the open it shows ([`crate::wire::Opened::serial`]),
//! so a reader never takes the last level's picture for the new one's.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use agent_proto::picture::{
    OpenParams, Opened, PictureCamera, PictureEvent, Ring, SlotMeta, Transport, fit, scale_rgba,
};
#[cfg(any(target_os = "macos", windows))]
use agent_proto::picture_surface::SurfaceBlock;
use agent_proto::{Notification, RpcError, code};

/// A picture whose newest frame nobody took for this long sleeps until it
/// is read.
pub const IDLE_AFTER: Duration = Duration::from_secs(1);

/// Queues one line for the connection that opened a picture; false when
/// its queue is full (the frame is still in the picture).
pub type EventSink = Box<dyn Fn(String) -> bool + Send>;

/// One drawn frame, in a texture of this process (`Rgba8Unorm`, alpha 1).
pub struct Frame {
    /// Counts the frames drawn, from 1.
    pub seq: u64,
    /// The open it shows.
    pub serial: u64,
    pub texture: wgpu::Texture,
    pub size: (u32, u32),
    pub camera: PictureCamera,
}

enum Out {
    Ring(Ring),
    #[cfg(any(target_os = "macos", windows))]
    Surface {
        block: SurfaceBlock,
        pair: Option<surfaces::Made>,
        generation: u64,
    },
}

impl Out {
    fn read_ack(&self) -> u64 {
        match self {
            Out::Ring(ring) => ring.read_ack(),
            #[cfg(any(target_os = "macos", windows))]
            Out::Surface { block, .. } => block.read_ack(),
        }
    }
}

struct Entry {
    conn: u64,
    width: u32,
    interval: Duration,
    out: Out,
    path: PathBuf,
    events: EventSink,
    /// Frames go out once the reply has.
    started: bool,
    opened: Instant,
    next_due: Instant,
    frame: u64,
    /// The newest [`Frame::seq`] published, and the open it shows.
    seq: u64,
    serial: u64,
    read_seen: u64,
    read_moved: Instant,
}

impl Entry {
    /// `level`: the open its picture must be of, or a later one.
    fn asleep(&mut self, now: Instant, level: u64) -> bool {
        let read = self.out.read_ack();
        if read != self.read_seen {
            self.read_seen = read;
            self.read_moved = now;
        }
        self.serial >= level
            && self.frame > read
            && now.saturating_duration_since(self.read_moved) >= IDLE_AFTER
    }
}

impl Drop for Entry {
    fn drop(&mut self) {
        match &self.out {
            Out::Ring(ring) => ring.mark_closed(),
            #[cfg(any(target_os = "macos", windows))]
            Out::Surface { block, .. } => block.mark_closed(),
        }
        let _ = std::fs::remove_file(&self.path);
    }
}

/// How the open pictures stand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Readers {
    /// Nobody has a picture open.
    None,
    /// Pictures are open and none is being read.
    Asleep,
    Awake,
}

/// The open pictures.
pub struct Pictures {
    dir: PathBuf,
    /// Why no surface can be shared, on this device.
    no_surface: Option<String>,
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    next_id: u64,
    open: BTreeMap<u64, Entry>,
    /// The open that began the level being drawn.
    level: u64,
}

impl Pictures {
    /// Pictures with their files in `dir`; `no_surface` refuses surfaces.
    pub fn new(dir: PathBuf, no_surface: Option<String>) -> Self {
        Self {
            dir,
            no_surface,
            inner: Mutex::default(),
        }
    }

    /// Pictures of what `device` draws, where the game keeps its own.
    pub fn of(device: &wgpu::Device) -> Self {
        #[cfg(any(target_os = "macos", windows))]
        let no_surface = gfx::surface::SharedSurface::supported(device).err();
        #[cfg(not(any(target_os = "macos", windows)))]
        let no_surface = {
            let _ = device;
            Some(agent_proto::picture_surface::NO_SURFACE.to_owned())
        };
        Self::new(agent_proto::cache_dir().join("pictures"), no_surface)
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Opens a picture for connection `conn`. Its frames start at
    /// [`Self::start`], once the reply is on its way.
    pub fn open(
        &self,
        conn: u64,
        params: &OpenParams,
        events: EventSink,
    ) -> Result<Opened, RpcError> {
        let unavailable = |why: String| RpcError::new(code::UNAVAILABLE, why);
        let (width, fps, transport) = params
            .resolve()
            .map_err(|e| RpcError::new(code::INVALID_PARAMS, e))?;
        let extension = match transport {
            Transport::Ring => "rgba",
            Transport::Surface => match &self.no_surface {
                Some(why) => return Err(unavailable(why.clone())),
                None => "surf",
            },
            Transport::Stream => {
                return Err(RpcError::new(
                    code::INVALID_PARAMS,
                    "level-view streams no JPEG: open a surface or a ring",
                ));
            }
        };
        agent_proto::picture::files_dir(&self.dir)
            .map_err(|e| unavailable(format!("creating {}: {e}", self.dir.display())))?;
        let mut inner = self.lock();
        inner.next_id += 1;
        let id = inner.next_id;
        let path = self
            .dir
            .join(format!("picture-{}-{id}.{extension}", std::process::id()));
        let out = make(transport, &path, width)
            .map_err(|e| unavailable(format!("creating {}: {e}", path.display())))?;
        let now = Instant::now();
        let entry = Entry {
            conn,
            width,
            interval: Duration::from_secs(1) / fps,
            out,
            path: path.clone(),
            events,
            started: false,
            opened: now,
            next_due: now,
            frame: 0,
            seq: 0,
            serial: 0,
            read_seen: 0,
            read_moved: now,
        };
        inner.open.insert(id, entry);
        Ok(Opened {
            id,
            transport,
            path: Some(path),
            size: if transport == Transport::Surface {
                [0, 0]
            } else {
                [width, width]
            },
            format: "rgba8".into(),
            fps,
        })
    }

    pub fn start(&self, id: u64) {
        if let Some(e) = self.lock().open.get_mut(&id) {
            let now = Instant::now();
            e.started = true;
            (e.opened, e.next_due, e.read_moved) = (now, now, now);
        }
    }

    pub fn close(&self, id: u64) -> bool {
        self.lock().open.remove(&id).is_some()
    }

    /// Closes what `conn` opened: it disconnected.
    pub fn close_conn(&self, conn: u64) {
        self.lock().open.retain(|_, e| e.conn != conn);
    }

    /// The level that began with open `level` is drawn next: every picture
    /// is awake until it has a frame of it.
    pub fn wait_for(&self, level: u64) {
        self.lock().level = level;
    }

    /// Whether anyone reads: the level is drawn for them.
    pub fn readers(&self, now: Instant) -> Readers {
        let mut readers = Readers::None;
        let mut inner = self.lock();
        let level = inner.level;
        for e in inner.open.values_mut().filter(|e| e.started) {
            readers = Readers::Asleep;
            if !e.asleep(now, level) {
                return Readers::Awake;
            }
        }
        readers
    }

    /// Gives `frame` to each awake picture that has not had it. Returns
    /// when to call again for the ones that could not take it yet (not
    /// due, or every surface still held by the reader).
    pub fn publish(&self, ctx: &gfx::GfxContext, frame: &Frame) -> Result<Option<Instant>, String> {
        /// How soon a reader that holds every surface is tried again.
        const HELD: Duration = Duration::from_millis(4);
        let now = Instant::now();
        let mut again: Option<Instant> = None;
        let mut pixels: Option<Vec<u8>> = None;
        let mut inner = self.lock();
        let level = inner.level;
        for (id, e) in inner.open.iter_mut() {
            if !e.started || e.seq == frame.seq || e.asleep(now, level) {
                continue;
            }
            if e.next_due > now {
                again = Some(again.map_or(e.next_due, |t| t.min(e.next_due)));
                continue;
            }
            if e.frame <= e.out.read_ack() {
                // Every frame before this one was read: the wait for the
                // reader starts with it, however long the picture rested.
                e.read_moved = now;
            }
            let number = e.frame + 1;
            let elapsed = now.saturating_duration_since(e.opened);
            let stamp = SlotMeta {
                frame: number,
                tick: Some(frame.serial),
                present: frame.seq,
                time_us: elapsed.as_micros() as u64,
                width: frame.size.0,
                height: frame.size.1,
                camera: Some(frame.camera),
            };
            let size = match &mut e.out {
                Out::Ring(ring) => {
                    if pixels.is_none() {
                        pixels = Some(read_rgba(ctx, frame)?);
                    }
                    let size = fit(frame.size, e.width);
                    let scaled =
                        scale_rgba(pixels.as_deref().unwrap_or_default(), frame.size, size);
                    ring.publish(
                        SlotMeta {
                            width: size.0,
                            height: size.1,
                            ..stamp
                        },
                        &scaled,
                    );
                    size
                }
                #[cfg(any(target_os = "macos", windows))]
                Out::Surface {
                    block,
                    pair,
                    generation,
                } => {
                    if !surfaces::publish(ctx, frame, block, pair, generation, stamp)? {
                        again = Some(again.map_or(now + HELD, |t| t.min(now + HELD)));
                        continue;
                    }
                    frame.size
                }
            };
            e.frame = number;
            e.seq = frame.seq;
            e.serial = frame.serial;
            e.next_due = now + e.interval;
            let event = PictureEvent {
                id: *id,
                frame: number,
                tick: Some(frame.serial),
                present: frame.seq,
                time_ms: elapsed.as_secs_f64() * 1000.0,
                width: size.0,
                height: size.1,
            };
            if let Ok(line) =
                serde_json::to_string(&Notification::event(agent_proto::Event::Picture(event)))
            {
                (e.events)(line);
            }
        }
        #[cfg(not(any(target_os = "macos", windows)))]
        let _ = HELD;
        Ok(again)
    }
}

fn make(transport: Transport, path: &Path, width: u32) -> std::io::Result<Out> {
    match transport {
        #[cfg(any(target_os = "macos", windows))]
        Transport::Surface => Ok(Out::Surface {
            block: SurfaceBlock::create(path)?,
            pair: None,
            generation: 0,
        }),
        _ => Ok(Out::Ring(Ring::create(path, (width, width))?)),
    }
}

/// `frame`'s pixels, RGBA8 with the top row first.
pub fn read_rgba(ctx: &gfx::GfxContext, frame: &Frame) -> Result<Vec<u8>, String> {
    gfx::readback::try_read_texture_timed(
        ctx,
        &frame.texture,
        wgpu::TextureAspect::All,
        4,
        frame.size,
    )
    .map(|(rgba, _)| rgba)
}

#[cfg(any(target_os = "macos", windows))]
mod surfaces {
    use std::time::Duration;

    use agent_proto::picture::SlotMeta;
    use agent_proto::picture_surface::{Pair, SURFACES, SurfaceBlock, SurfaceMeta};
    use gfx::surface::SharedSurface;

    use super::Frame;

    /// How long the copy may take on the GPU before the frame is given up.
    const COPY_TIMEOUT: Duration = Duration::from_secs(2);

    /// The surfaces of one size.
    pub struct Made {
        size: (u32, u32),
        surfaces: [SharedSurface; SURFACES],
        textures: [wgpu::Texture; SURFACES],
    }

    fn make(ctx: &gfx::GfxContext, size: (u32, u32)) -> Result<Made, String> {
        let surfaces = [
            SharedSurface::create(size)?,
            SharedSurface::create(size)?,
            SharedSurface::create(size)?,
        ];
        let usage = wgpu::TextureUsages::COPY_DST;
        let textures = [
            surfaces[0].texture(&ctx.device, "level surface 0", usage)?,
            surfaces[1].texture(&ctx.device, "level surface 1", usage)?,
            surfaces[2].texture(&ctx.device, "level surface 2", usage)?,
        ];
        Ok(Made {
            size,
            surfaces,
            textures,
        })
    }

    /// Copies `frame` into a surface the reader does not hold and publishes
    /// it once the GPU has written it. False when the reader holds them.
    pub fn publish(
        ctx: &gfx::GfxContext,
        frame: &Frame,
        block: &SurfaceBlock,
        pair: &mut Option<Made>,
        generation: &mut u64,
        stamp: SlotMeta,
    ) -> Result<bool, String> {
        if pair.as_ref().is_none_or(|p| p.size != frame.size) {
            let made = make(ctx, frame.size)?;
            *generation += 1;
            block.set_pair(Pair {
                generation: *generation,
                ids: [
                    made.surfaces[0].id(),
                    made.surfaces[1].id(),
                    made.surfaces[2].id(),
                ],
                size: made.size,
            });
            *pair = Some(made);
        }
        let Some(made) = pair.as_ref() else {
            return Ok(false);
        };
        let Some(writing) = block.begin_write() else {
            return Ok(false);
        };
        let (width, height) = frame.size;
        let mut encoder = ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("level surface copy"),
            });
        encoder.copy_texture_to_texture(
            frame.texture.as_image_copy(),
            made.textures[writing.slot].as_image_copy(),
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        ctx.queue.submit([encoder.finish()]);
        let (tx, copied) = std::sync::mpsc::channel();
        ctx.queue.on_submitted_work_done(move || {
            let _ = tx.send(());
        });
        if let Err(why) = gfx::readback::wait_for_callback(&ctx.device, &copied, Some(COPY_TIMEOUT))
        {
            block.abort(writing);
            return Err(format!("the picture surface copy: {why}"));
        }
        let meta = SurfaceMeta {
            frame: stamp.frame,
            generation: *generation,
            tick: stamp.tick,
            present: stamp.present,
            time_us: stamp.time_us,
            width,
            height,
            camera: stamp.camera,
        };
        block.publish(writing, meta);
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pictures(name: &str) -> (Pictures, PathBuf) {
        let dir =
            std::env::temp_dir().join(format!("level-view-pictures-{name}-{}", std::process::id()));
        (
            Pictures::new(dir.clone(), Some("no surface here".into())),
            dir,
        )
    }

    fn ring() -> OpenParams {
        OpenParams {
            width: Some(64),
            fps: None,
            transport: Some(Transport::Ring),
            asked: None,
        }
    }

    #[test]
    fn a_picture_nobody_reads_falls_asleep_and_wakes_when_read() {
        let (p, dir) = pictures("asleep");
        let now = Instant::now();
        assert_eq!(p.readers(now), Readers::None);
        let opened = p.open(1, &ring(), Box::new(|_| true)).unwrap();
        assert_eq!(p.readers(now), Readers::None, "no frame before the reply");
        p.start(opened.id);
        assert_eq!(
            p.readers(Instant::now()),
            Readers::Awake,
            "it waits for its first frame"
        );
        // A frame went out and nobody took it.
        let path = opened.path.unwrap();
        let (ring, camera) = (Ring::open(&path).unwrap(), None);
        {
            let mut inner = p.lock();
            let e = inner.open.get_mut(&opened.id).unwrap();
            e.frame = 1;
            let Out::Ring(out) = &e.out else {
                panic!("a ring")
            };
            out.publish(
                SlotMeta {
                    frame: 1,
                    tick: Some(1),
                    present: 1,
                    time_us: 0,
                    width: 2,
                    height: 1,
                    camera,
                },
                &[0; 8],
            );
        }
        assert_eq!(p.readers(Instant::now() + IDLE_AFTER * 2), Readers::Asleep);
        assert!(ring.read_newest(&mut Vec::new()).is_some());
        let later = Instant::now() + IDLE_AFTER * 2;
        assert_eq!(p.readers(later), Readers::Awake);

        // The next frame is not taken either, and another level opens: the
        // picture is awake until it has had a frame of that one.
        let publish = |frame, serial| {
            let mut inner = p.lock();
            let e = inner.open.get_mut(&opened.id).unwrap();
            (e.frame, e.serial) = (frame, serial);
        };
        publish(2, 1);
        assert_eq!(p.readers(later + IDLE_AFTER), Readers::Asleep);
        p.wait_for(2);
        assert_eq!(p.readers(later + IDLE_AFTER), Readers::Awake);
        publish(3, 2);
        assert_eq!(p.readers(later + IDLE_AFTER), Readers::Asleep);
        p.close_conn(2);
        assert!(path.exists(), "another connection's end closes nothing");
        p.close_conn(1);
        assert_eq!(p.readers(Instant::now()), Readers::None);
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn what_this_process_cannot_share_is_refused_so_the_reader_opens_a_ring() {
        let (p, dir) = pictures("refused");
        let open = |transport| {
            p.open(
                1,
                &OpenParams {
                    transport: Some(transport),
                    ..Default::default()
                },
                Box::new(|_| true),
            )
        };
        assert_eq!(
            open(Transport::Surface).unwrap_err().code,
            code::UNAVAILABLE
        );
        assert_eq!(
            open(Transport::Stream).unwrap_err().code,
            code::INVALID_PARAMS
        );
        assert!(open(Transport::Ring).is_ok());
        let _ = std::fs::remove_dir_all(dir);
    }
}
