//! Stage 3's walk host. The guest runs its sorted handlers; the sorted
//! pools come from the world's ready state. A sorted entry's parts are
//! drawn from the world's layer-15 set by `native_layers_glue`'s answer
//! (`TransparentAnswer`), which skips the guest's handler. A range the walk
//! hands here is the guest's handler running because that answer refused
//! the entry (its cause counted `scene_kept_15_geometry_draw_<cause>`, or
//! `scene_kept_15_geometry_<name>`): the set holds no draw for it, so the
//! range is dropped by name, `layer_plan_15_transparent_range_dropped`.

use std::sync::Arc;

use render_bridge::native_transparents::{self, IndexRange};
use timeline::native::{ReservationCause, Stage};

struct Walk {
    state: crate::native_world_glue::State,
}

impl native_transparents::WalkHost for Walk {
    fn sorted_pools(&self, mem: &dyn guest_layout::memory::GuestMemory) -> Option<Arc<std::collections::BTreeSet<u32>>> {
        let state = self.state.lock().ok()?;
        let ready = crate::native_world_glue::current_ready(&state, mem)?;
        Some(Arc::clone(&ready.water.get()?.0.pools))
    }

    fn draw(&self, _: &mut dyn guest_layout::memory::GuestMemory, _: Stage, _: IndexRange) -> Result<(), ReservationCause> {
        render_bridge::native_layers::count(15, "transparent_range_dropped", 1);
        Ok(())
    }
}

pub fn install(state: crate::native_world_glue::State) {
    native_transparents::set_walk_host(Arc::new(Walk { state }));
}
