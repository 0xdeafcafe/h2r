//! Always-connected neutral pads on a range of ports, for local players
//! that no person holds: `h2 play --players N` puts one on each port after
//! the first (docs/platform/input/input.md, "Neutral pads"). Nothing presses
//! them here; the agent API's `input.pad` merges its steps over their reads
//! once the guest has opened them.

use crate::HostBackend;
use crate::host::{HostPad, HostPadId};

/// Neutral pads on ports `first..first + count`, each asking for its own
/// port. Ports past the fourth are dropped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NeutralPads {
    first: usize,
    count: usize,
}

impl NeutralPads {
    pub fn new(first: usize, count: usize) -> Self {
        let first = first.min(super::page::PORTS);
        Self { first, count: count.min(super::page::PORTS - first) }
    }
}

impl HostBackend for NeutralPads {
    fn name(&self) -> &str {
        "neutral"
    }

    fn poll(&mut self) -> Vec<HostPad> {
        (self.first..self.first + self.count)
            .map(|port| HostPad {
                id: HostPadId(port as u64),
                name: format!("Neutral pad {}", port + 1),
                state: Default::default(),
                physical: false,
                supports_rumble: false,
            })
            .collect()
    }

    fn preferred_port(&self, id: HostPadId) -> Option<usize> {
        Some(id.0 as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::ConvertConfig;
    use crate::{InputManager, PortIndex};

    #[test]
    fn each_pad_takes_its_own_port_and_reads_neutral() {
        let mut m = InputManager::new(ConvertConfig::default()).unwrap();
        m.add_backend(Box::new(NeutralPads::new(1, 3)));
        m.sync();
        assert_eq!(m.connected_mask(), 0b1110);
        let h = m.open(PortIndex::new(3).unwrap()).unwrap();
        m.poll(h).unwrap();
        let g = m.peek_state(h).unwrap().gamepad;
        assert_eq!(g.buttons, Default::default());
        assert!(g.analog.iter().all(|a| *a == 0));
    }

    #[test]
    fn ports_past_the_fourth_are_dropped() {
        assert_eq!(NeutralPads::new(1, 9).poll().len(), 3);
        assert!(NeutralPads::new(4, 1).poll().is_empty());
        assert!(NeutralPads::new(1, 0).poll().is_empty());
    }
}
