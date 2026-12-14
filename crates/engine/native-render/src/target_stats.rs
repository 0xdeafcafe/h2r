//! The renderer's size-bound targets by kind, for `render.stats`' `targets`
//! (docs/extensions/agent/agent-api-render.md, "render.stats"): the display's
//! set, each eye's and the scope's scratch set, summed. The renderer
//! publishes the table after each display draw.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, Once};

/// One kind of target: how many textures are alive and their bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Kind {
    pub count: u64,
    pub bytes: u64,
}

/// The kinds' table: `scene`, `game`, `unbound_depth`, `reflection`,
/// `stereo`, `clouds`, and `sets` (the live target sets: the display's,
/// each eye's, the scope's; no bytes).
pub type Table = BTreeMap<&'static str, Kind>;

/// Account for each renderer independently. The public table is the
/// latest display draw, whereas the recorder sums all live renderers.
#[derive(Debug)]
pub(crate) struct DisplayBytes {
    total: mem_watch::Gauge,
    scene: mem_watch::Gauge,
    game: mem_watch::Gauge,
    pixels: mem_watch::Gauge,
}

impl Default for DisplayBytes {
    fn default() -> Self {
        static TOTAL: mem_watch::Counter = mem_watch::Counter::new("native.display_target_bytes");
        static SCENE: mem_watch::Counter = mem_watch::Counter::new("native.display_scene_bytes");
        static GAME: mem_watch::Counter = mem_watch::Counter::new("native.display_game_bytes");
        static PIXELS: mem_watch::Counter = mem_watch::Counter::new("native.display_raster_pixels");
        Self {
            pixels: PIXELS.track(0),
            total: TOTAL.track(0),
            scene: SCENE.track(0),
            game: GAME.track(0),
        }
    }
}

impl DisplayBytes {
    pub(crate) fn update(&mut self, table: &Table, raster: (u32, u32)) {
        self.pixels.set(u64::from(raster.0) * u64::from(raster.1));
        self.total.set(table.values().map(|kind| kind.bytes).sum());
        self.scene.set(table.get("scene").map_or(0, |k| k.bytes));
        self.game.set(table.get("game").map_or(0, |k| k.bytes));
    }
}

struct SubmissionCounts {
    registered: Once,
    pending: AtomicU64,
    peak: AtomicU64,
}

/// The encoder owns one ticket until wgpu delivers completion or discards
/// the callback. No waits, polls or handles to the device in the recorder.
struct Pending(&'static SubmissionCounts);

impl Drop for Pending {
    fn drop(&mut self) {
        self.0.pending.fetch_sub(1, Relaxed);
    }
}

impl SubmissionCounts {
    const fn new() -> Self {
        Self {
            registered: Once::new(),
            pending: AtomicU64::new(0),
            peak: AtomicU64::new(0),
        }
    }

    fn track(
        &'static self,
        encoder: &wgpu::CommandEncoder,
        pending: &'static str,
        peak: &'static str,
    ) {
        self.registered.call_once(|| {
            mem_watch::register_probe(pending, move || self.pending.load(Relaxed));
            mem_watch::register_probe(peak, move || self.peak.load(Relaxed));
        });
        let depth = self.pending.fetch_add(1, Relaxed) + 1;
        self.peak.fetch_max(depth, Relaxed);
        let ticket = Pending(self);
        encoder.on_submitted_work_done(move || drop(ticket));
    }
}

pub(crate) fn track_submission(encoder: &wgpu::CommandEncoder, source: gfx::timing::Source) {
    static DISPLAY: SubmissionCounts = SubmissionCounts::new();
    static PRIVATE: SubmissionCounts = SubmissionCounts::new();
    match source {
        gfx::timing::Source::Display => DISPLAY.track(
            encoder,
            "native.display_submits_pending",
            "native.display_submits_peak",
        ),
        gfx::timing::Source::Private => PRIVATE.track(
            encoder,
            "native.private_submits_pending",
            "native.private_submits_peak",
        ),
    }
}

static TABLE: Mutex<Option<Table>> = Mutex::new(None);

/// Replaces the published table.
pub fn publish(table: Table) {
    *TABLE.lock().unwrap_or_else(|e| e.into_inner()) = Some(table);
}

/// The last published table; `None` before the first display draw.
pub fn snapshot() -> Option<Table> {
    TABLE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The bytes of a texture of `size` texels per layer, `levels` mips and
/// `layers` layers.
pub fn texture_bytes(
    format: wgpu::TextureFormat,
    size: (u32, u32),
    levels: u32,
    layers: u32,
) -> u64 {
    let texel = u64::from(format.block_copy_size(None).unwrap_or(8));
    let mut total = 0u64;
    for level in 0..levels.max(1) {
        let (w, h) = ((size.0 >> level).max(1), (size.1 >> level).max(1));
        total += u64::from(w) * u64::from(h) * texel;
    }
    total * u64::from(layers.max(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_stats_replaces_each_display_breakdown_and_clears_absent_targets() {
        let mut bytes = DisplayBytes::default();
        let kind = |bytes| Kind { count: 1, bytes };
        bytes.update(&Table::from([
            ("scene", kind(11)),
            ("game", kind(7)),
            ("clouds", kind(3)),
        ]), (1920, 1080));
        assert_eq!(bytes.pixels.get(), 1920 * 1080);
        assert_eq!(
            (bytes.total.get(), bytes.scene.get(), bytes.game.get()),
            (21, 11, 7)
        );
        bytes.update(&Table::from([("scene", kind(5))]), (640, 480));
        assert_eq!(bytes.pixels.get(), 640 * 480);
        assert_eq!(
            (bytes.total.get(), bytes.scene.get(), bytes.game.get()),
            (5, 5, 0)
        );
    }

    #[test]
    fn target_stats_retires_completed_and_abandoned_submissions() {
        static SUBMITS: SubmissionCounts = SubmissionCounts::new();
        let Ok(ctx) = gfx::GfxContext::headless() else {
            return;
        };
        let tracked = || {
            let encoder = ctx.device.create_command_encoder(&Default::default());
            SUBMITS.track(&encoder, "test.submits_pending", "test.submits_peak");
            encoder
        };
        let first = tracked();
        let second = tracked();
        assert_eq!(mem_watch::probe_values()["test.submits_pending"], 2);
        drop(first);
        assert_eq!(SUBMITS.pending.load(Relaxed), 1);
        ctx.queue.submit([second.finish()]);
        ctx.device
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
        assert_eq!(SUBMITS.pending.load(Relaxed), 0);
        assert_eq!(mem_watch::probe_values()["test.submits_peak"], 2);
    }

    #[test]
    fn a_texture_counts_every_level_and_layer() {
        let f = wgpu::TextureFormat::Rgba8Unorm;
        assert_eq!(texture_bytes(f, (4, 4), 1, 1), 64);
        assert_eq!(texture_bytes(f, (4, 4), 3, 1), 64 + 16 + 4);
        assert_eq!(texture_bytes(f, (4, 4), 1, 2), 128);
    }
}
