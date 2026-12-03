//! Extension points in a native frame, after records are built, before
//! each view is extracted, after the last view, and around the HUD that
//! `one_frame` draws in Rust (docs/rewrites/native-render/ui/native-hud-overlay.md, "The
//! HUD draw in Rust").
use std::sync::Arc;
use runtime::Runtime;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum At {
    /// The frame step's entry (`RENDER_FRAME`'s body, before the views),
    /// where the frame-private stores enter. [`Records`] are empty.
    FrameStart,
    /// The frame step's exit, once the present is made and before the
    /// frame returns: where the stores leave. [`Records`] are empty.
    FrameEnd,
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

#[derive(Clone)]
pub struct Row {
    pub feature: &'static str,
    pub at: At,
    pub label: &'static str,
    /// Where the builder declared the row.
    pub source: &'static std::panic::Location<'static>,
    pub(crate) run: Arc<Callback>,
}

pub fn run(rt: &Runtime, at: At, records: &mut Records) {
    if let Some(rows) = rt.read_dispatch(|d| d.plan_data::<Vec<Row>>()) {
        for row in rows.iter().filter(|row| row.at == at) {
            (row.run)(rt, records);
        }
    }
}
