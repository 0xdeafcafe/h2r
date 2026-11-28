//! Build the views consumed by the native frame graph.

mod menu;
mod upkeep;

use engine::view_records::{self as vr, Float};
use guest_layout::points;
use hooks::Builder;
use runtime::{CpuAbi, ExecCtx, GuestFault, TransferAbi};

/// `render_views`' frame counter (`0x004ba034`, incremented at its
/// entry), which the tick reads.
pub const FRAME_COUNTER: u32 = 0x004b_a034;

/// The side view entered by a model widget.
pub const SIDE_VIEW: &str = "one_frame: model widget has no scene producer";

fn game_views(cpu: &mut CpuAbi, ctx: &mut ExecCtx, at: u32) -> Result<TransferAbi, GuestFault> {
    let float = Float {
        mxcsr: cpu.mxcsr,
        x87_control: cpu.x87.control,
        x87_tag: cpu.x87.tag,
    };
    hooks::entry::start_with(cpu, ctx, at, |cx| Box::pin(async move {
        let call = cx.write(|m| {
            let built = vr::build(m, float)
                .unwrap_or_else(|why| panic!("one_frame: view records: {}", why.name()));
            built.proposal.apply(m).expect("one_frame: unwritable view records");
            built.call
        });
        let suspended = upkeep::suspend_pool(&cx).await?;
        upkeep::game_begin(&cx, &call).await?;
        if call.eax != 0 {
            panic!("one_frame: game view has no scene producer");
        }
        if suspended {
            cx.write(upkeep::resume_pool)?;
        }
        cx.write(|m| m.set_u32(upkeep::VIEW_MODE, 0))?;
        Ok(guest_layout::entry::Ret::new(0, 0))
    }))
}

pub const GUEST_CALLS: &[u32] = &[upkeep::CACHE_RELEASE];

/// Places the four entries, each replacing its guest body.
pub fn install(b: &mut Builder) {
    b.raw()
        .implement(
            &points::RENDER_GAME_VIEWS,
            "one_frame: the game views",
            game_views,
        )
        .replaces_guest();
    b.calls_guest_slice(GUEST_CALLS);
    menu::install(b);
    b.raw()
        .implement(
            &points::RENDER_SIDE_VIEW,
            "one_frame: the side view",
            |_, _, _| unimplemented!("{SIDE_VIEW}"),
        )
        .replaces_guest();
}
