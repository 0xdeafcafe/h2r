//! A model at rest drawn from its meshes and base textures alone.

use std::collections::HashMap;

use map::FourCC;
use scenario_core::geometry::{cross, dot, sub};
use scenario_core::scene::{Blend, Mesh, Scene, base_value};

use crate::draw::{self, Skin, Tri};
use crate::{Picture, light};

/// `mesh` of `scene`, `size` large, seen as its `group` is. What is seen
/// through is left out, unless holes are cut in it; `leafy` when it is a
/// plant, whose leaves are cut out of solid shaders too.
pub fn scene_model(scene: &Scene, mesh: &Mesh, group: Option<FourCC>, leafy: bool, size: [u32; 2]) -> Result<Picture, String> {
    let (mut tris, mut skins) = (Vec::new(), Vec::new());
    let mut known: HashMap<(Option<usize>, bool), Option<usize>> = HashMap::new();
    let (mut value, mut area) = (0.0, 0.0);
    for batch in &mesh.batches {
        let clear = batch.blend != Blend::Opaque;
        let image = batch.texture.and_then(|t| scene.textures.get(t));
        let skin = *known.entry((batch.texture, clear)).or_insert_with(|| {
            let skin = image.and_then(|i| Skin::new(i.width, i.height, i.rgba.clone(), clear || leafy));
            (!clear || skin.as_ref().is_some_and(|s| s.holes)).then(|| {
                skins.push(skin);
                skins.len() - 1
            })
        });
        let Some(skin) = skin else { continue };
        let read = image.map(|i| base_value(&i.rgba));
        for t in batch.indices.as_chunks::<3>().0 {
            let [Some(a), Some(b), Some(c)] = t.map(|i| batch.vertices.get(i as usize)) else { continue };
            let at = [a, b, c].map(|v| v.position);
            let across = cross(sub(at[1], at[0]), sub(at[2], at[0]));
            let twice = dot(across, across).sqrt();
            if let Some(read) = read.filter(|_| twice.is_finite()) {
                (value, area) = (value + twice * read, area + twice);
            }
            tris.push(Tri { at, uv: [a, b, c].map(|v| [v.uv[0] * batch.scale[0], v.uv[1] * batch.scale[1]]), skin });
        }
    }
    let gain = light::auto_brightness((area > 0.0).then(|| value / area)) / light::DEFAULT_BRIGHTNESS;
    draw::object(&tris, &skins, size, gain, group)
}

#[cfg(test)]
mod tests {
    use scenario_core::geometry::WorldPart;
    use scenario_core::scene::Image;

    use super::*;

    fn wall() -> WorldPart {
        let positions = vec![[0.0, -1.0, 0.0], [0.0, 1.0, 0.0], [0.0, 1.0, 1.0], [0.0, -1.0, 1.0]];
        let uvs = vec![[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
        WorldPart { normals: vec![[1.0, 0.0, 0.0]; 4], positions, uvs, tris: vec![[0, 1, 2], [0, 2, 3]], ..WorldPart::default() }
    }

    fn seen(blend: Blend, pixel: [u8; 4]) -> Result<Picture, String> {
        let scene = Scene { textures: vec![Image { width: 8, height: 8, rgba: pixel.repeat(64) }], ..Scene::default() };
        let mut mesh = Mesh::default();
        mesh.push(Some(0), None, blend, &wall());
        scene_model(&scene, &mesh, Some(FourCC(*b"scen")), false, draw::SIZE)
    }

    #[test]
    fn a_solid_mesh_has_its_colour_and_glass_is_not_drawn() {
        let red = seen(Blend::Opaque, [200, 40, 40, 90]).unwrap();
        let most = red.rgba.as_chunks::<4>().0.iter().filter(|p| p[3] == 255).max_by_key(|p| p[0]).unwrap();
        assert!(most[0] > 2 * most[1], "{most:?}");
        assert!(seen(Blend::Additive, [200, 40, 40, 90]).is_err());
    }
}
