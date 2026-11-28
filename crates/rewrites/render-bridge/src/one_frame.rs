//! One render pipeline (docs/graphics/render-loop.md, "One frame"): the
//! guest's four view entries are Rust, and no guest render loop runs
//! under them. The frame graph (`native_render::frame_graph`) owns the
//! frame's targets, binds and clears; what draws in it comes from the
//! scene (`scene-extract`, `frame-scene`).
//!
//! | Entry | Guest | Here |
//! |---|---|---|
//! | `render_game_views` `0x002234e0` | the view records, then `render_views` `0x0002b5d0` and per record `render_game_view` `0x0002b790` or the alternate view `0x0002c790` | [`game_views`]: the records (`engine::view_records`), the frame counter, then the first record's gap |
//! | the frame outside a game view `0x002232a0` | `0x0002c8a0`: the view begin, the view setup, the movie `0x00156040`, the UI walk `0x00147af1`, the loading text `0x00213f10`, `0x00214940`, the view end | a gap ([`OUTSIDE_VIEW`]) |
//! | the frame loop's view `0x0002ca00` (from `0x0012b6f0`) | the view setup, its draw callback `0x002233a0`, the view end | a gap ([`LOOP_VIEW`]) |
//! | the side view `0x0002c560` (from `0x002b0e12`) | a view with its own `render_scene_passes` | a gap ([`SIDE_VIEW`]) |
//!
//! Each guest body is cut (`replaces_guest`): the lift leaves it and
//! what only it reaches out. A frame this cannot draw yet panics, named
//! `one_frame: <gap>`; the gaps are the list of producers still to write
//! (the keep note `sweep/one-pipeline.md`).
//!
//! The writes the tick reads that `render_views` made
//! (docs/graphics/framescene.md, 5.2) are made here: the view records,
//! the split globals and countdowns ([`engine::view_records::build`]) and
//! the frame counter [`FRAME_COUNTER`].

use std::sync::Arc;

use engine::view_records::{self as vr, Float};
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points;
use hooks::Builder;
use runtime::{CpuAbi, ExecCtx, GuestFault, TransferAbi};

/// `render_views`' frame counter (`0x004ba034`, incremented at its
/// entry), which the tick reads.
pub const FRAME_COUNTER: u32 = 0x004b_a034;

/// The frame outside a game view's gap.
pub const OUTSIDE_VIEW: &str = "one_frame: outside view: no scene producer for the menus (UI walk 0x00147af1), the movie (0x00156040) or the loading text (0x00213f10, 0x00214940)";
/// The frame loop's view's gap.
pub const LOOP_VIEW: &str =
    "one_frame: loop view 0x0002ca00: no scene producer for its draw callback 0x002233a0";
/// The side view's gap.
pub const SIDE_VIEW: &str =
    "one_frame: side view 0x0002c560: no scene producer for its scene passes";

/// The first record `render_views` would have drawn, as the gap it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gap {
    /// A game view (record kind 0): its view build (camera, visibility,
    /// gathers) and every stage producer.
    Game { record: u32 },
    /// The alternate view (any other kind: the frame's last record is
    /// kind 1), `0x0002c790`: the HUD and the UI over the views.
    Alternate { record: u32, kind: u32 },
}

impl std::fmt::Display for Gap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Gap::Game { record } => write!(
                f,
                "one_frame: game view {record}: no scene view build (camera 0x0002f970, visibility 0x00040e90) or stage producers (scene passes 0x0002bcd0)"
            ),
            Gap::Alternate { record, kind } => write!(
                f,
                "one_frame: alternate view {record} (kind {kind}): no scene producer for the HUD and UI (0x0002c790)"
            ),
        }
    }
}

/// The frame's records: `count` of them from [`vr::RECORDS`], the views
/// then the frame's last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Records {
    pub count: u32,
}

impl Records {
    /// The first record's gap; `None` with no records.
    pub fn gap(&self, m: &dyn GuestMemory) -> Result<Option<Gap>, MemFault> {
        if self.count == 0 {
            return Ok(None);
        }
        let kind = m.u32(vr::RECORDS)?;
        Ok(Some(if kind == 0 {
            Gap::Game { record: 0 }
        } else {
            Gap::Alternate { record: 0, kind }
        }))
    }
}

/// `render_game_views` up to its views, and `render_views`' tick-visible
/// begin: the records, the split globals and countdowns written, then
/// the frame counter. A refusal panics by name.
pub fn begin(m: &mut dyn GuestMemory, float: Float) -> Records {
    let built = vr::build(&*m, float)
        .unwrap_or_else(|why| unimplemented!("one_frame: view records: {}", why.name()));
    if built.proposal.apply(m).is_err() {
        unimplemented!("one_frame: view records: unwritable");
    }
    let Ok(frame) = m.u32(FRAME_COUNTER) else {
        unimplemented!("one_frame: the frame counter does not read")
    };
    if m.set_u32(FRAME_COUNTER, frame.wrapping_add(1)).is_err() {
        unimplemented!("one_frame: the frame counter does not write");
    }
    // `render_views` takes the records, the views then the last, in EAX.
    Records {
        count: built.call.eax,
    }
}

fn game_views(cpu: &mut CpuAbi, ctx: &mut ExecCtx, _: u32) -> Result<TransferAbi, GuestFault> {
    let rt = Arc::clone(ctx.runtime());
    let gap = {
        let mut mem = rt.memory();
        let float = Float {
            mxcsr: cpu.mxcsr,
            x87_control: cpu.x87.control,
            x87_tag: cpu.x87.tag,
        };
        let records = begin(&mut *mem, float);
        records.gap(&*mem).unwrap_or_else(|f| {
            unimplemented!("one_frame: record 0 does not read at {:#x}", f.addr)
        })
    };
    if let Some(gap) = gap {
        unimplemented!("{gap}");
    }
    rt.memory().ret(cpu, 0)
}

/// Places the four entries, each replacing its guest body.
pub fn install(b: &mut Builder) {
    b.raw()
        .implement(
            &points::RENDER_GAME_VIEWS,
            "one_frame: the game views",
            game_views,
        )
        .replaces_guest();
    b.raw()
        .implement(
            &points::RENDER_OUTSIDE_VIEW,
            "one_frame: the frame outside a game view",
            |_, _, _| unimplemented!("{OUTSIDE_VIEW}"),
        )
        .replaces_guest();
    b.raw()
        .implement(
            &points::RENDER_LOOP_VIEW,
            "one_frame: the frame loop's view",
            |_, _, _| unimplemented!("{LOOP_VIEW}"),
        )
        .replaces_guest();
    b.raw()
        .implement(
            &points::RENDER_SIDE_VIEW,
            "one_frame: the side view",
            |_, _, _| unimplemented!("{SIDE_VIEW}"),
        )
        .replaces_guest();
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    #[test]
    fn the_first_records_kind_names_its_gap() {
        let mut g = FakeGuest::new();
        g.map(0x0047_f000, 0x1000);
        assert_eq!(
            Records { count: 0 }.gap(&g).unwrap(),
            None,
            "no records, no gap"
        );
        assert_eq!(
            Records { count: 2 }.gap(&g).unwrap(),
            Some(Gap::Game { record: 0 })
        );
        g.put_u32(vr::RECORDS, 1);
        assert_eq!(
            Records { count: 2 }.gap(&g).unwrap(),
            Some(Gap::Alternate { record: 0, kind: 1 })
        );
        assert!(
            Gap::Game { record: 0 }
                .to_string()
                .starts_with("one_frame: game view 0")
        );
    }
}
