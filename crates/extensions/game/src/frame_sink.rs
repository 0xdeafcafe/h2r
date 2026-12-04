//! Where a sealed frame's readback and a present's capture check go, without
//! core naming the consumer (docs/dev/crate-structure.md, "The `game`
//! split"). The frame writer (`crate::frame_writer`: `render.capture`,
//! `H2_BOOT_GFX`, the VR eye stream) puts itself in through
//! `crate::registration::register_frame_sink`; the render glue and the
//! presents call it here. With no sink in there is no consumer: no frame
//! carries a readback and no present checks a capture, which is the normal
//! state of a build without the writer.

use std::sync::OnceLock;

/// What the render glue and the presents ask of the frame writer.
pub trait FrameSink: Send + Sync {
    /// The readback present `n`'s sealed frame carries, if anything wants it.
    fn readback(&self, n: u64) -> Option<native_render::Readback>;
    /// Present `n` begins.
    fn present(&self, n: u64);
}

static SINK: OnceLock<&'static dyn FrameSink> = OnceLock::new();

/// Puts the sink in; the first one stays.
pub fn set_sink(sink: &'static dyn FrameSink) {
    let _ = SINK.set(sink);
}

/// The readback present `n`'s sealed frame carries; none without a sink.
pub fn readback(n: u64) -> Option<native_render::Readback> {
    SINK.get().and_then(|s| s.readback(n))
}

/// Present `n` begins; nothing without a sink.
pub fn present(n: u64) {
    if let Some(s) = SINK.get() {
        s.present(n);
    }
}
