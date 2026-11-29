//! Firefight on the rules runtime: the wave director's VM, built from a
//! definition, and the host that runs it (docs/game/rules-engine-modes.md,
//! "Firefight: waves of AI").
//!
//! The director is a rules script (`content/modes/rules/firefight.rules`)
//! with the definition's tuning and tables as a generated module
//! (`::firefight::script::load`). [`FirefightHost`] owns that VM; the
//! Firefight feature's host log (`crate::firefight::host`) steps it each
//! tick and applies the commands it returns.

use ::firefight::script::{self, ScriptRefusal};
use ::firefight::{Def, Settings};
use ::rules::vm::{RulesExt, ScriptError, Vm};

/// The Firefight director's VM, with the definition it was built from.
pub struct FirefightHost {
    def: Def,
    vm: Vm,
    teams: u8,
}

impl FirefightHost {
    /// Start a match: build the VM from the definition's rules script. The
    /// definition must be structurally valid.
    pub fn start(def: Def, settings: Settings) -> Result<Self, ScriptRefusal> {
        let ir = script::load(&def)?;
        let seed = script::match_seed(&def, &ir, settings.seed)?;
        let bits = script::options(&ir, &settings);
        Ok(Self {
            teams: def.teams,
            vm: Vm::new(ir, bits, seed)?,
            def,
        })
    }

    /// Resume from saved VM state, e.g. a film key or a host handover.
    pub fn resume(def: Def, settings: &Settings, ext: RulesExt) -> Result<Self, ScriptRefusal> {
        let ir = script::load(&def)?;
        let bits = script::options(&ir, settings);
        Ok(Self {
            teams: def.teams,
            vm: Vm::resume(ir, bits, ext)?,
            def,
        })
    }

    /// The definition the script was built from.
    pub fn def(&self) -> &Def {
        &self.def
    }

    /// The definition's player teams: 1, or 2.
    pub fn teams(&self) -> u8 {
        self.teams
    }

    pub fn vm(&self) -> &Vm {
        &self.vm
    }

    /// The VM state: what `SimExt` carries for the mode.
    pub fn ext(&self) -> &RulesExt {
        self.vm.ext()
    }

    /// The script error that stopped the VM, if one did.
    pub fn error(&self) -> Option<ScriptError> {
        self.vm.ext().stopped
    }
}
