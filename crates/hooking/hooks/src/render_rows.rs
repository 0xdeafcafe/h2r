//! Extension points in a native frame, when poses and records are built, before
//! each view is extracted, after the last view, and around the HUD that
//! `one_frame` draws in Rust (docs/engine/native-render/ui/native-hud-overlay.md, "The
//! HUD draw in Rust").
use guest_layout::GuestMemory;
use runtime::Runtime;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum At {
    /// The frame step's entry (`RENDER_FRAME`'s body, before the views),
    /// where the frame-private stores enter. [`Records`] are empty.
    FrameStart,
    /// The frame step's exit, once the present is made and before the
    /// frame returns: where the stores leave. [`Records`] are empty.
    FrameEnd,
    /// After the frame's object copy, before it is shared by the views.
    Poses,
    Start,
    View,
    ViewEnd,
    End,
    /// Before a local user's HUD. [`Records`]: `base` the view record,
    /// `count` the user (`[0x004b9ed8]`).
    Hud,
    /// The motion sensor's anchor is placed: `base` the anchor's two
    /// floats, `count` the anchor id (2, bottom left).
    HudSensor,
    /// The motion sensor is drawn, or skipped. `base` and `count` as
    /// [`At::HudSensor`].
    HudSensorEnd,
    /// After the user's HUD. `base` and `count` as [`At::Hud`].
    HudEnd,
}

#[derive(Clone, Copy, Debug)]
pub struct Records {
    pub base: u32,
    pub count: u32,
}

pub type Callback = dyn Fn(&Runtime, &mut Records) + Send + Sync;
pub type PoseCallback = dyn Fn(&dyn GuestMemory, &mut dyn GuestMemory) + Send + Sync;

#[derive(Clone)]
pub enum RowRun {
    Records(Arc<Callback>),
    Poses(Arc<PoseCallback>),
}

#[derive(Clone)]
pub struct Row {
    pub feature: &'static str,
    pub at: At,
    pub label: &'static str,
    /// Where the builder declared the row.
    pub source: &'static std::panic::Location<'static>,
    pub(crate) run: RowRun,
}

pub fn run(rt: &Runtime, at: At, records: &mut Records) {
    if let Some(rows) = rt.read_dispatch(|d| d.plan_data::<Vec<Row>>()) {
        for row in rows.iter().filter(|row| row.at == at) {
            if let RowRun::Records(run) = &row.run {
                run(rt, records);
            }
        }
    }
}

/// The writable memory here is only the frame's private object pool.
pub fn run_poses(rt: &Runtime, guest: &dyn GuestMemory, objects: &mut dyn GuestMemory) {
    if let Some(rows) = rt.read_dispatch(|d| d.plan_data::<Vec<Row>>()) {
        for row in rows.iter() {
            if let RowRun::Poses(run) = &row.run {
                run(guest, objects);
            }
        }
    }
}
