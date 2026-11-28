//! The three backdrop draws share the guest's material and target setup.
use std::sync::Arc;

use guest_layout::{memory::GuestMemory, points::ui_render::*};
use engine::ui_backdrop;
use runtime::abi::TransferAbi;
use timeline::native::{Metric, Stage, Ui};

use hooks::{Builder, Call, Flow};

use super::kept::{self, OverlayKind};
use super::{HudVertices, host, ui};

/// A pass's fan as the guest built it.
enum Fan {
    Wash(HudVertices),
    Tint(HudVertices),
    Composite(ui_backdrop::Fan<2>),
}

#[derive(Clone, Copy)]
enum Pass {
    Wash,
    Tint,
    Composite,
}

impl Pass {
    fn tail(self) -> u32 {
        match self {
            Self::Wash => BACKDROP_WASH_TAIL,
            Self::Tint => BACKDROP_TINT_TAIL,
            Self::Composite => BACKDROP_COMPOSITE_TAIL,
        }
    }
}

fn fan_stack(mem: &dyn GuestMemory, esp: u32, pass: Pass) -> Option<u32> {
    match pass {
        Pass::Wash => Some(esp),
        Pass::Tint | Pass::Composite if mem.u32(esp).ok() == Some(7) => esp.checked_add(4),
        _ => None,
    }
}

fn draw(c: &mut Call<'_>, pass: Pass) -> Option<TransferAbi> {
    Stage::Ui.count(Metric::WalkExamined, 1);
    let rt = Arc::clone(c.ctx.runtime());
    if !rt.read_dispatch(|dispatch| dispatch.has_resume(pass.tail())) {
        Ui::BackdropEntry.count();
        return None;
    }
    let mut mem = rt.memory();
    // In the HUD these are the motion sensor's fans (the sensor calls
    // `0x002548f0` at `0x001a295b`), counted when nothing draws them.
    let hud = kept::in_hud();
    let refuse = || {
        if hud {
            kept::count(OverlayKind::MotionSensor, "inputs");
        }
        refuse_inputs()
    };
    let Some(esp) = fan_stack(&*mem, c.cpu.esp, pass) else {
        return refuse();
    };
    // All three layouts write UV to register 1. Wash starts in the middle
    // of the inline branch, before any of its push words or flags change.
    if c.cpu.ebx != 1 || (!matches!(pass, Pass::Composite) && c.cpu.ebp != 0) {
        return refuse();
    }
    let mut mxcsr = c.cpu.mxcsr;
    let Some(host) = host() else {
        if hud {
            kept::count(OverlayKind::MotionSensor, "host");
        }
        Ui::BackdropReservation.count();
        ui::record(false);
        return None;
    };
    let vertices = match pass {
        Pass::Wash => mem
            .u32(esp.wrapping_add(ui_backdrop::WASH_PARAMETER))
            .ok()
            .and_then(|value| ui_backdrop::wash(&*mem, value, c.cpu.edi, &mut mxcsr))
            .map(Fan::Wash),
        Pass::Tint => ui_backdrop::tint(&*mem).map(Fan::Tint),
        Pass::Composite => {
            let read = |at: u32| mem.u32(at).ok();
            let centre = read(esp.wrapping_add(ui_backdrop::COMPOSITE_CENTER)).filter(|&c| c != 0);
            centre
                .and_then(|c| Some([read(c)?, read(c.wrapping_add(4))?]))
                .zip(read(esp.wrapping_add(ui_backdrop::COMPOSITE_HALF_EXTENT)))
                .and_then(|(centre, half)| ui_backdrop::composite(centre, half, &mut mxcsr))
                .map(Fan::Composite)
        }
    };
    let Some(vertices) = vertices else {
        return refuse();
    };
    if hud {
        kept::begin(OverlayKind::MotionSensor);
    }
    let drawn = match &vertices {
        Fan::Wash(v) => host.backdrop_wash(&mut *mem, v),
        Fan::Tint(v) => host.draw_quad(&mut *mem, v),
        Fan::Composite(v) => host.backdrop_composite(&mut *mem, v),
    };
    if hud {
        kept::end(drawn);
    }
    ui::record(drawn);
    if !drawn {
        Ui::BackdropReservation.count();
        return None;
    }
    c.cpu.esp = esp;
    c.cpu.mxcsr = mxcsr;
    // End leaves the position register selector in EDI. The wash and
    // composite epilogues immediately overwrite it.
    c.cpu.edi = u32::MAX;
    Ui::BackdropNative.count();
    Some(TransferAbi::resume(pass.tail()))
}

fn refuse_inputs() -> Option<TransferAbi> {
    Ui::BackdropInputs.count();
    Stage::Ui.count(Metric::WalkRefusedInputs, 1);
    None
}

pub(super) fn place(b: &mut Builder<'_>) {
    for (site, pass) in [
        (&BACKDROP_WASH, Pass::Wash),
        (&BACKDROP_TINT, Pass::Tint),
        (&BACKDROP_COMPOSITE, Pass::Composite),
    ] {
        b.raw()
            .before(site, "native_ui_backdrop_fan", move |c| {
                Ok(draw(c, pass).map_or(Flow::Continue, Flow::Return))
            })
            .context_only()
            .optional();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    #[test]
    fn api_fans_require_the_guest_begin_argument() {
        let mut mem = FakeGuest::new();
        let esp = 0x1000;
        mem.put_u32(esp, 6);
        assert_eq!(fan_stack(&mem, esp, Pass::Tint), None);
        assert_eq!(fan_stack(&mem, esp, Pass::Wash), Some(esp));
        mem.put_u32(esp, 7);
        assert_eq!(fan_stack(&mem, esp, Pass::Tint), Some(esp + 4));
        assert_eq!(fan_stack(&mem, esp, Pass::Composite), Some(esp + 4));
    }
}
