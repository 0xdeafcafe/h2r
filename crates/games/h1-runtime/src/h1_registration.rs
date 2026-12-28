//! Halo 1's contributions to the hook plan shared by boot and the browser.

pub struct Halo1;

/// The movement store lives in the simulation's save. This observer
/// carries no state of its own.
struct MovementLifetime;

impl hooks::Feature for MovementLifetime {
    fn manifest(&self) -> hooks::Manifest {
        hooks::Manifest::new("h1-movement-lifetime", "Release deleted Halo 1 units")
            .doc("docs/games/h1/physics.md")
    }

    fn build(&self, b: &mut hooks::Builder) -> Result<(), hooks::BuildError> {
        b.frame().on_tick("Release deleted Halo 1 units", |_| h1_sim::store::retire_deleted());
        b.snapshot(hooks::SnapshotPolicy::Stateless);
        Ok(())
    }
}

impl game_core::GameFeatures for Halo1 {
    fn before_layout(&self, features: &mut hooks::Registry) -> anyhow::Result<()> {
        features
            .add(&MovementLifetime)
            .map_err(|e| anyhow::anyhow!("Halo 1 movement lifetime: {e}"))?;
        // The co-op roster seam: every seat the cyborg, in its own colour.
        crate::h1_coop_roster::register();
        features
            .add(&crate::h1_recordings::Playback)
            .map_err(|e| anyhow::anyhow!("recorded animation playback: {e}"))?;
        features
            .add(&crate::h1_passengers::Passengers)
            .map_err(|e| anyhow::anyhow!("h1 passengers: {e}"))?;
        Ok(())
    }

    fn before_script_vm(&self, features: &mut hooks::Registry) -> anyhow::Result<()> {
        for effect in [
            &crate::h1_particle_physics::H1ParticlePhysics as &dyn hooks::Feature,
            &crate::h1_flag::H1Flag,
            &crate::h1_glow::H1Glow,
            &crate::h1_lightning::H1Lightning,
            &crate::h1_sound_promotion::H1SoundPromotion,
        ] {
            features
                .add(effect)
                .map_err(|e| anyhow::anyhow!("installing {}: {e}", effect.manifest().id))?;
        }
        features
            .add(&crate::h1_conversation::Conversations)
            .map_err(|e| {
                anyhow::anyhow!("installing converted conversation playback and casting: {e}")
            })?;
        features
            .add(&crate::h1_command_atoms::CommandAtoms)
            .map_err(|e| anyhow::anyhow!("Halo 1 command lists: {e}"))?;
        features
            .add(&crate::h1_squad_storage::SquadStorage)
            .map_err(|e| anyhow::anyhow!("campaign squad pools: {e}"))?;
        Ok(())
    }

    fn after_health(&self, features: &mut hooks::Registry) -> anyhow::Result<()> {
        features
            .add(&crate::h1_ai_control::AiControl)
            .map_err(|e| anyhow::anyhow!("Halo 1 AI control: {e}"))?;
        features
            .add(&crate::h1_script_builtins::ScriptBuiltins::default())
            .map_err(|e| anyhow::anyhow!("Halo 1 script builtins: {e}"))?;
        Ok(())
    }

    fn after_hud_swap(&self, features: &mut hooks::Registry) -> anyhow::Result<()> {
        crate::h1_hud_text::install(features)
            .map_err(|e| anyhow::anyhow!("installing Halo 1 HUD text: {e}"))?;
        Ok(())
    }

    fn before_post(&self, features: &mut hooks::Registry) -> anyhow::Result<()> {
        features
            .add(&crate::h1_projectiles::Projectiles)
            .map_err(|e| anyhow::anyhow!("Halo 1 projectile flight: {e}"))?;
        features
            .add(&crate::h1_scope_zoom::ScopeZoom)
            .map_err(|e| anyhow::anyhow!("Halo 1 scope zoom: {e}"))?;
        Ok(())
    }
}

/// The boot plan checks these guest targets alongside the shared inventory.
pub const GUEST_CALL_LISTS: &[(&str, &[u32])] = &[
    ("h1_ai_control", crate::h1_ai_control::GUEST_CALLS),
    ("h1_ai_control::actors", crate::h1_ai_control::actors::GUEST_CALLS),
    ("h1_ai_control::auto_migration", crate::h1_ai_control::auto_migration::GUEST_CALLS),
    ("h1_ai_control::follow", crate::h1_ai_control::follow::GUEST_CALLS),
    ("h1_ai_control::platoons", crate::h1_ai_control::platoons::GUEST_CALLS),
    ("h1_ai_control::speech", crate::h1_ai_control::speech::GUEST_CALLS),
    ("h1_ai_control::squad_control", crate::h1_ai_control::squad_control::GUEST_CALLS),
    ("h1_ai_control::uncover", crate::h1_ai_control::uncover::GUEST_CALLS),
    ("h1_ai_control::uncover_targetless", crate::h1_ai_control::uncover_targetless::GUEST_CALLS),
    ("h1_ai_control::vehicles", crate::h1_ai_control::vehicles::GUEST_CALLS),
    ("h1_command_atoms", crate::h1_command_atoms::GUEST_CALLS),
    ("h1_command_atoms::motion", crate::h1_command_atoms::motion::GUEST_CALLS),
    ("h1_command_atoms::performance", crate::h1_command_atoms::performance::GUEST_CALLS),
    ("h1_conversation", crate::h1_conversation::GUEST_CALLS),
    ("h1_conversation::automatic", crate::h1_conversation::automatic::GUEST_CALLS),
    ("h1_conversation::cast", crate::h1_conversation::cast::GUEST_CALLS),
    ("h1_conversation::physical", crate::h1_conversation::physical::GUEST_CALLS),
    ("h1_conversation::search", crate::h1_conversation::search::GUEST_CALLS),
    ("h1_conversation::visibility", crate::h1_conversation::visibility::GUEST_CALLS),
    ("h1_flag", crate::h1_flag::GUEST_CALLS),
    ("h1_hud_text::controls", crate::h1_hud_text::controls::GUEST_CALLS),
    ("h1_hud_text::prompts", crate::h1_hud_text::prompts::GUEST_CALLS),
    ("h1_recordings", crate::h1_recordings::GUEST_CALLS),
    ("h1_script_builtins", crate::h1_script_builtins::GUEST_CALLS),
];

#[cfg(test)]
mod tests {
    /// The Halo 1 effects boot registers on every map refused the bounce
    /// search's first fork as "not audited": their state is all guest
    /// memory (tags, the cloth array, the mixer's clock).
    #[test]
    fn halo1_effects_are_stateless() {
        let mut r = hooks::Registry::new(hooks::Switches::defaults());
        for f in [
            &crate::h1_flag::H1Flag as &dyn hooks::Feature,
            &crate::h1_glow::H1Glow,
            &crate::h1_lightning::H1Lightning,
            &crate::h1_sound_promotion::H1SoundPromotion,
        ] {
            assert!(r.add(f).unwrap());
        }
        let plan = r.build(&hooks::Base).unwrap();
        let mut policies: Vec<_> = plan
            .snapshot
            .iter()
            .map(|f| (f.id, f.policy.name()))
            .collect();
        policies.sort();
        assert_eq!(
            policies,
            vec![
                ("h1-flag", "stateless"),
                ("h1-glow", "stateless"),
                ("h1-lightning", "stateless"),
                ("h1-sound-promotion", "stateless"),
            ]
        );
        assert_eq!(plan.snapshot_blockers(), vec![]);
    }
}
