//! The per-tick script update over the world's scripts section.
use crate::table::{Shared, lock};
use hs::vm::{Answer, Engine, Fault, Pass, Vm, VmImage, VmLimits, VmResult, VmState};
use hs::{Catalog, Scenario};

/// A VM bound to the world's scripts section: it reads the section before
/// an update when a restore replaced it, and writes it back after.
pub struct ScriptRuntime<'a> {
    pub vm: Vm<'a>,
    shared: Shared,
    seen: u64,
}

impl<'a> ScriptRuntime<'a> {
    /// A runtime over `shared`, under the scenario's own limits
    /// ([`VmLimits::for_scenario`]: retail's for a retail map). A state the
    /// section already holds (a restored save) is loaded; a state for
    /// another scenario is refused.
    pub fn new(
        scenario: &'a Scenario,
        catalog: &'a Catalog,
        image: &'a VmImage,
        shared: Shared,
    ) -> Result<Self, hs::vm::StateError> {
        Self::with_limits(scenario, catalog, image, shared, VmLimits::for_scenario(scenario))
    }

    /// [`Self::new`] under `limits` (threads, global cells, syntax nodes,
    /// stack, step bound): retail's are [`VmLimits::RETAIL`]. A scenario
    /// the limits do not hold is refused by name
    /// ([`hs::vm::StateError::Limits`]), and so is a state the section
    /// holds that needs more slots than `limits` allows.
    pub fn with_limits(
        scenario: &'a Scenario,
        catalog: &'a Catalog,
        image: &'a VmImage,
        shared: Shared,
        limits: VmLimits,
    ) -> Result<Self, hs::vm::StateError> {
        let mut rt = Self { vm: Vm::with_limits(scenario, catalog, image, limits)?, shared, seen: 0 };
        rt.pull()?;
        Ok(rt)
    }

    /// Load the section if a restore or clear changed it since the last sync.
    fn pull(&mut self) -> Result<(), hs::vm::StateError> {
        let t = lock(&self.shared);
        if t.generation() != self.seen {
            self.seen = t.generation();
            if let Some(state) = t.state() {
                self.vm.import_state(state.clone())?;
            }
        }
        Ok(())
    }

    fn commit(&mut self) {
        let state: VmState = self.vm.export_state();
        lock(&self.shared).set(state);
    }

    /// New-map initialization: threads and global initializers (`0x002090a0`).
    /// A pass parked at an engine call ([`Pass::Pending`]) is finished with
    /// [`Self::resume`]; the section is written when the pass is done.
    pub fn initialize(&mut self, e: &mut dyn Engine) -> VmResult<Pass> {
        let r = self.vm.initialize(e);
        self.settle(r)
    }

    /// One scheduler pass (`0x00209310`), parked as [`Self::initialize`]'s.
    pub fn update(&mut self, e: &mut dyn Engine) -> Result<Pass, hs::vm::StateError> {
        self.pull()?;
        let pass = self.vm.update(e);
        if pass == Pass::Done {
            self.commit();
        }
        Ok(pass)
    }

    /// Finish the parked call and carry the pass on.
    pub fn resume(&mut self, e: &mut dyn Engine, answer: Answer) -> VmResult<Pass> {
        let r = self.vm.resume(e, answer);
        self.settle(r)
    }

    fn settle(&mut self, r: VmResult<Pass>) -> VmResult<Pass> {
        if !matches!(r, Ok(Pass::Pending)) {
            self.commit();
        }
        r
    }

    pub fn take_faults(&mut self) -> Vec<Fault> {
        self.vm.take_faults()
    }
}

/// The VM's own surface (threads, globals, strings, command threads) stays
/// reachable on the runtime; the section-syncing calls above take priority.
impl<'a> std::ops::Deref for ScriptRuntime<'a> {
    type Target = Vm<'a>;
    fn deref(&self) -> &Vm<'a> {
        &self.vm
    }
}

impl std::ops::DerefMut for ScriptRuntime<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.vm
    }
}
