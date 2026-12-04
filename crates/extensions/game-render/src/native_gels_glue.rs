//! Target 13's gel binding. The light draws its shader gel from the scene
//! (`crate::native_gels_scene`, docs/rewrites/native-render/objects/native-gels.md, "The gel from
//! the scene"); [`Binding`] is the gel's key and guest size the light
//! graph samples it by.

use native_render::gels::Key;

/// Level zero of target 13 as a producer left it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Binding {
    pub key: Key,
    pub guest_size: (u32, u32),
}

impl Binding {
    /// Generated target 13 is linear: its shader coordinates are guest
    /// texels, even when the sampled target is larger.
    pub fn tex_scale(self) -> [f32; 4] {
        [1.0 / self.guest_size.0 as f32, 1.0 / self.guest_size.1 as f32, 1.0, 1.0]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gel_samples_in_guest_texels() {
        let key = Key { sequence: 1, definition: 2, shader: 3, surface: 4 };
        let binding = Binding { key, guest_size: (32, 16) };
        assert_eq!(binding.tex_scale(), [1.0 / 32.0, 1.0 / 16.0, 1.0, 1.0]);
    }
}
