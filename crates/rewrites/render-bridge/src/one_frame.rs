//! Build the views consumed by the native frame graph.

mod alternate;
mod game;
mod late;
pub(crate) mod menu;
mod tail;
mod upkeep;

use engine::view_records::{self as vr, Float};
use guest_layout::points;
use hooks::Builder;
use runtime::{CpuAbi, ExecCtx, GuestFault, TransferAbi};

/// `render_views`' frame counter (`0x004ba034`, incremented at its
/// entry), which the tick reads.
pub const FRAME_COUNTER: u32 = 0x004b_a034;

fn game_views(cpu: &mut CpuAbi, ctx: &mut ExecCtx, at: u32) -> Result<TransferAbi, GuestFault> {
    let float = Float {
        mxcsr: cpu.mxcsr,
        x87_control: cpu.x87.control,
        x87_tag: cpu.x87.tag,
    };
    let mut frame_cpu = *cpu;
    let fpu = engine::light_constants::Fpu { mxcsr: cpu.mxcsr, x87_control: cpu.x87.control };
    hooks::entry::start_with(cpu, ctx, at, |cx| Box::pin(async move {
        let call = cx.write(|m| {
            let built = vr::build(m, float)
                .unwrap_or_else(|why| panic!("one_frame: view records: {}", why.name()));
            built.proposal.apply(m).expect("one_frame: unwritable view records");
            built.call
        });
        let suspended = upkeep::suspend_pool(&cx).await?;
        upkeep::game_begin(&cx, &call).await?;
        for i in 0..call.eax {
            let addr = vr::RECORDS + i * vr::RECORD_SIZE;
            if cx.read(|m| m.u32(addr))? == 0 {
                game::environment(&cx, addr).await?;
                let stack = cx.entry().esp;
                let (key, camera) = cx.write(|m| game::open_view(m, addr, fpu, stack))?;
                crate::native_first_person::frame_prepare(&cx).await?;
                cx.write(|m| game::draw_view(m, key, camera, fpu, stack))?;
                alternate::player(&cx, addr, fpu).await?;
            } else {
                alternate::draw(&cx, addr, fpu).await?;
            }
        }
        cx.write(|m| tail::finish(m, &mut frame_cpu))?;
        cx.write(upkeep::finish)?;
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
    b.calls_guest_slice(alternate::GUEST_CALLS);
    b.calls_guest_slice(game::GUEST_CALLS);
    menu::install(b);
    b.raw()
        .implement_async(
            &points::RENDER_SIDE_VIEW,
            "one_frame: the side view",
            |cx| Box::pin(game::side(cx)),
        )
        .replaces_guest();
}
