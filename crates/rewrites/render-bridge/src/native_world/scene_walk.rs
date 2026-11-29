//! Scene front-end hooks. Every operation is synchronous against the active
//! render memory. A walk of the render callers' that the cut cannot make is
//! `unimplemented!`; a walk from any other caller continues into the guest.

use guest_layout::memory::GuestMemory;
use guest_layout::points;
use engine::render::light_gather::{LIGHT_VIS, object_shadows::caster, passes};
use engine::render_loop::world_walk::{self, Walk};
use native_render::skip;
use timeline::native::{Metric, Stage};

use hooks::{Builder, Flow};

pub(super) fn install(b: &mut Builder) {
    for (point, walk, site, cleanup) in [
        (&points::WORLD_CLUSTER_RECORDS, Walk::Clusters, world_walk::CLUSTERS_RETURN, 0),
        (&points::WORLD_PLACEMENT_RECORDS, Walk::Placements, world_walk::PLACEMENTS_RETURN, 4),
    ] {
        b.raw().before(point, "native_world_visible_sections", move |c| {
            let visited = {
                let mut m = c.ctx.runtime().memory();
                let vis = match walk {
                    Walk::Clusters => c.cpu.ebx,
                    Walk::Placements => match m.u32(c.cpu.esp.wrapping_add(4)) {
                        Ok(vis) => vis,
                        // No frame to read: not a caller this cut knows.
                        Err(_) => return Ok(Flow::Continue),
                    },
                };
                let sp = c.cpu.esp;
                // A walk from neither the main view's loop nor the caster
                // is another caller's: the guest's.
                if m.u32(sp).ok() != Some(site) && !caster_walk(&*m, sp, walk, vis) {
                    return Ok(Flow::Continue);
                }
                world_walk::publish(&mut *m, vis, walk, c.cpu.mxcsr, c.cpu.x87.control)
            };
            let Some(sections) = visited else {
                // A gap: the walk's sections draw as nothing.
                crate::gap::once(format_args!("world walk: the {walk:?} record walk does not publish (rounding mode or visibility)"));
                return c.ret(cleanup).map(Flow::Return);
            };
            Stage::World.count(Metric::WalkSections, u64::from(sections));
            c.ret(cleanup).map(Flow::Return)
        }).context_only();
    }

    b.raw().before(&points::WORLD_VISIBILITY_FLAGS, "native_world_resident_row", |c| {
        let (resume, sections) = {
            let mut m = c.ctx.runtime().memory();
            let sp = c.cpu.esp;
            let (walk, index, resume) = match m.u32(sp).ok() {
                Some(0x0013_33b5) => (Walk::Clusters, c.cpu.edi, 0x0013_3509),
                Some(0x0013_3582) => (Walk::Placements, c.cpu.ebx, 0x0013_36d8),
                // Another caller's row: the guest's.
                _ => return Ok(Flow::Continue),
            };
            let sections = sp.checked_add(4).and_then(|at| m.u32(at).ok()).and_then(|vis| {
                world_walk::publish_slice(&mut *m, vis, walk, c.cpu.mxcsr, c.cpu.x87.control, Some(index))
            });
            let Some(sections) = sections else {
                // A gap: the row draws as nothing.
                crate::gap::once(format_args!("world walk: the {walk:?} resident row {index} does not publish"));
                c.cpu.esp = c.cpu.esp.wrapping_add(8);
                return Ok(Flow::Return(runtime::TransferAbi::resume(resume)));
            };
            (resume, sections)
        };
        // Finish this one iteration at the real post-record call site.
        // The loop reloads the list and counts and preserves its cursor.
        c.cpu.esp = c.cpu.esp.wrapping_add(8);
        Stage::World.count(Metric::WalkSections, u64::from(sections));
        Ok(Flow::Return(runtime::TransferAbi::resume(resume)))
    }).context_only();

    b.raw().before(&points::RENDER_STATES, "native_world_shader_states", |c| {
        let Some(layer) = crate::native_world_layers::current() else { return Ok(Flow::Continue) };
        if layer.site != native_render::world_layers::Site::Scene { return Ok(Flow::Continue); }
        let mut m = c.ctx.runtime().memory();
        if !world_shader_state_list(&*m, c.cpu.esp, layer.number) { return Ok(Flow::Continue); }
        crate::render_loop::world_states(c.cpu, &mut m).map(Flow::Return)
    }).context_only();
}

/// The caster calls `0x0002cbc0`, which saves EBX before both walks and
/// pushes one argument for the placement walk. Match both return slots.
fn caster_walk(m: &dyn GuestMemory, sp: u32, walk: Walk, vis: u32) -> bool {
    let (inner, outer_offset) = match walk {
        Walk::Clusters => (0x0002_cbd1, 8),
        Walk::Placements => (0x0002_cbd7, 12),
    };
    vis == LIGHT_VIS && m.u32(sp).ok() == Some(inner)
        && sp.checked_add(outer_offset).and_then(|slot| passes::caller(m, slot))
            == Some(caster::RECORDS_RETURN)
}

// Stack at RENDER_STATES, through the standard material handler only.
// 16b90 saves five words and pushes the list. 1bbf0 saves EBX and
// pushes seven arguments. 4d9c0 saves three words and pushes five.
fn world_shader_state_list(m: &dyn GuestMemory, sp: u32, layer: u32) -> bool {
    if !matches!(layer, 1 | 3 | 5 | 7 | 8) || sp.checked_add(0x6c).is_none() { return false; }
    if m.u32(sp).ok() != Some(0x0001_6efe) || m.u32(sp+0x1c).ok() != Some(0x0001_bd4c)
        || m.u32(sp+0x40).ok() != Some(0x0004_da93) || m.u32(sp+0x64).ok() != Some(0x0004_d5d7) {
        return false;
    }
    let Ok(index) = m.u32(sp+0x68) else { return false };
    index < 0x352 && m.u32(skip::RENDER_RECORDS + index*skip::RENDER_RECORD_SIZE + 4).ok() == Some(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::memory::FlatMemory;
    #[test]
    fn shadow_record_walks_require_the_caster_and_the_correct_visibility() {
        let sp = 0x1000;
        let mut m = FlatMemory::new(sp, 16);
        for (walk, inner, offset) in [(Walk::Clusters, 0x2cbd1, 8), (Walk::Placements, 0x2cbd7, 12)] {
            m.set_u32(sp, inner).unwrap();
            m.set_u32(sp + offset, caster::RECORDS_RETURN).unwrap();
            assert!(caster_walk(&m, sp, walk, LIGHT_VIS));
            assert!(!caster_walk(&m, sp, walk, engine::render::light_gather::MAIN_VIS));
            m.set_u32(sp + offset, 0).unwrap();
            assert!(!caster_walk(&m, sp, walk, LIGHT_VIS));
        }
    }

    #[test]
    fn shader_state_skip_requires_a_bsp_record_and_the_complete_opaque_call_chain() {
        let mut m = FlatMemory::new(skip::RENDER_RECORDS, 1024);
        let sp = skip::RENDER_RECORDS + 512;
        for (n, pc) in [(0, 0x16efe), (0x1c, 0x1bd4c), (0x40, 0x4da93), (0x64, 0x4d5d7)] {
            m.set_u32(sp+n, pc).unwrap();
        }
        m.set_u32(skip::RENDER_RECORDS+4, u32::MAX).unwrap();
        assert!(world_shader_state_list(&m, sp, 1));
        assert!(!world_shader_state_list(&m, sp, 12));
        m.set_u32(skip::RENDER_RECORDS+4, 0).unwrap();
        assert!(!world_shader_state_list(&m, sp, 1));
        m.set_u32(skip::RENDER_RECORDS+4, u32::MAX).unwrap();
        m.set_u32(sp+0x40, 17).unwrap();
        assert!(!world_shader_state_list(&m, sp, 1));
    }

    #[test]
    fn the_master_switch_gates_the_walk() {
        for (switches, on) in [("", true)] {
            assert_eq!(crate::native_world::on(&hooks::Switches::parse(switches).unwrap()), on);
        }
    }
}
