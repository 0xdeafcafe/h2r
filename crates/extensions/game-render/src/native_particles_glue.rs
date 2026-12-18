//! The particle stage's hosts: the effects' (`native_particles_admission`),
//! the particle walk's (`native_particle_systems`), which publishes the
//! walks answered in Rust as GPU particle systems, and the particle
//! models' (`native_particle_models_glue`), which draws a sorted
//! location's `PRTM` particles.

/// Installs the three.
pub fn install() {
    crate::native_particles_admission::install();
    crate::native_particle_systems::install();
    crate::native_particle_models_glue::install();
}
