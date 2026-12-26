//! Monitor stream precondition shared by the remaining world passes.
use super::Guest;

const MONITOR_HEAD: u32 = 0x0048_0154;
const MONITOR_END: u32 = 0x0048_0158;

/// The step's entry condition: the monitor stream must be off, because
/// step functions append a timer record while `[MONITOR_HEAD] <
/// [MONITOR_END]` (sim-rewrite-havok.md §3.3). A read that faults declines.
pub(super) fn monitor_off(g: &Guest) -> bool {
    g.u32(MONITOR_HEAD)
        .is_ok_and(|head| g.u32(MONITOR_END).is_ok_and(|end| head >= end))
}

#[cfg(test)]
mod tests {
    use super::*;
    use runtime::guest::Permissions;

    #[test]
    fn the_step_declines_while_the_monitor_stream_is_on() {
        let mut g = Guest::new();
        g.map_zeroed(0x0048_0000, 0x1000, Permissions::RW).unwrap();
        assert!(monitor_off(&g));
        g.set_u32(MONITOR_END, 8).unwrap();
        g.set_u32(MONITOR_HEAD, 0).unwrap();
        assert!(!monitor_off(&g));
        g.set_u32(MONITOR_HEAD, 8).unwrap();
        assert!(monitor_off(&g));
        let unmapped = Guest::new();
        assert!(!monitor_off(&unmapped));
    }
}
