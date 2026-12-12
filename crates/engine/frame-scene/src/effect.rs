//! The effects a view draws, typed (docs/engine/frame-scene/frame-scene.md, 5.2 and
//! 10): particles, effect quads, contrail ribbons and billboards (light
//! volumes, lens-flare reflections) as items of one list
//! in the guest's visit order. An item carries the sim-owned state it was
//! built from (datum indices) and the vertex registers its draw sets, so
//! `native_render`'s effect stage turns the list into its `particles` and
//! `effect_geometry` instance streams without reading the guest.
//!
//! The list holds what the draws produce. The effects random word and the
//! `0x00174420` visibility and location stamps are not here: the effects
//! shadow keeps them render-private (framescene.md, 5.2).

use serde::Serialize;

use crate::builder::{BuildError, SceneBuilder};
use crate::scene::ViewKind;

/// Vertex registers an item sets (`v0` is the corner stream).
pub const REGISTERS: usize = 16;

/// One vertex register, as four words that keep NaN payloads and signed zero.
pub type Register = [u32; 4];

/// A particle's quad, as the emitter `0x0023ed30` writes it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ParticleQuad {
    /// The `particle_system` datum index the particle belongs to.
    pub system: u16,
    /// The particle's index in the system's particles.
    pub particle: u16,
    /// The registers the emitter sets; unset ones keep the draw's defaults.
    pub registers: [Option<Register>; REGISTERS],
}

/// What a polygon effect's setup (`0x00043720`, the material block `0x00052d40`
/// reads) leaves for its draw: the bitmap and image it samples, the blend
/// mode and the combiner and map flags (`native_render::contrail_material`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct EffectMaterial {
    /// The bitmap tag's datum.
    pub bitmap: u32,
    pub image: i16,
    /// The blend mode, an index of `0x000142f0`'s tables (0 to 11).
    pub blend: i16,
    /// Block `+0x28`: bit 1 the three-stage combiner.
    pub flags: u8,
    /// Block `+0x2e`: bit 0 point filter, bit 1 clamp U, bit 2 clamp V.
    pub map_flags: u8,
}

/// One effect quad (`0x0004b252`).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct EffectQuad {
    /// The `effect` datum index.
    pub effect: u16,
    /// Its four corners' vertices, `stride` bytes each (20: position and
    /// texture coordinates), as the builder fills them.
    pub vertices: Vec<u8>,
    pub stride: u32,
    pub material: EffectMaterial,
}

/// One contrail ribbon (`0x0004b28c`): a strip of `stride`-byte vertices
/// (24: position, texture coordinates and a `D3DCOLOR`).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Ribbon {
    /// The `effect` datum index the contrail belongs to.
    pub effect: u16,
    pub vertices: Vec<u8>,
    pub stride: u32,
    pub material: EffectMaterial,
}

/// Which draw a [`Billboard`] is, and the combiner its pass builds.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub enum BillboardPass {
    /// A light volume's sample (`0x0004f7e0`'s setup `0x0004fe20`): one
    /// combiner, the bitmap times the vertex colour times its alpha, blended
    /// `ONE`, `INVSRCALPHA` with alpha 0 (blend mode 3's sum).
    LightVolume,
    /// A lens flare's reflection (`0x0002e9e0`), drawn with the flare pass
    /// (`0x0002df00`, after the screen effects): its two combiners
    /// (`0x0002e11f`..`0x0002e15b`) make `s (1 - v) t^6 + v t` with alpha
    /// the vertex alpha, blended `SRCALPHA`, `ONE`. `secondary` is `s`,
    /// register 8's first word: `1 - reflection +0x20`, held to `[0, 1]`.
    Reflection { secondary: f32 },
}

/// One screen-facing quad: the leaf `0x000480a0`'s, built from the
/// light volume's samples or a lens flare's reflection. The leaf projects
/// `position` and spans `extent` along the quad's own axes, turned by
/// `turn`, scaled to pixels at the point's depth: a quad of the camera's
/// right and up through `position`. Its corners take the texture
/// coordinates `(1, 0)` at `(+x, +y)` round to `(0, 1)` at `(-x, -y)`, and
/// `colour` at every corner.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Billboard {
    pub position: [f32; 3],
    /// The leaf's second and third arguments: half the quad's width and
    /// height, in world units.
    pub extent: [f32; 2],
    /// The turn's cosine and sine (the leaf's fourth and fifth arguments).
    pub turn: [f32; 2],
    /// A `D3DCOLOR` (the leaf's sixth argument, register 9).
    pub colour: u32,
    /// Tested `LESSEQUAL` against the scene's depth, or not tested.
    pub depth_tested: bool,
    pub pass: BillboardPass,
    pub material: EffectMaterial,
}

/// One weather plate (`0x00037a60`): a view-sized sheet of the `weat`
/// tag's block (stride `0x3a8`), three scrolling bitmap layers, depth
/// tested GREATER against the scene's depth and tinted per player. It
/// draws in slot 9 ([`WeatherPlate::SLOT`]). Every field is what the
/// guest function reads, so the draw needs no guest memory.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct WeatherPlate {
    /// The block element's index.
    pub element: u16,
    /// The view's player (`[0x00485600]`): the per-player state at
    /// `element + 0xb8 * player` is the plate's scroll and tint.
    pub player: u8,
    /// The view window in pixels: left, top, right, bottom
    /// (`0x0048564a`, `0x00485648`, `0x0048564e`, `0x0048564c`).
    pub window: [i16; 4],
    /// The three layers' bitmap tag datums (element `+4`, `+0xc`, `+0x14`).
    pub bitmaps: [u32; 3],
    /// Each layer's scale (element `+0x48 + 4 * layer`).
    pub layer_scale: [f32; 3],
    /// Each layer's scroll offset in the sheet's texture space: the player
    /// state's `+0x11c + 8 * layer` and `+0x120 + 8 * layer`, times the
    /// layer's scale (what the guest sets as vertex constant `0x15 + layer`).
    pub scroll: [[f32; 2]; 3],
    /// The placement inputs the guest hands `0x0003a5c0` (element `+0x80`, `+0x84`).
    pub extent: [f32; 2],
    /// The player state's per-layer sheet size (`+0x134`, `+0x138`, `+0x13c`).
    pub size: [f32; 3],
    /// The sheet's colour: the player state's `+0xec..+0xf4` times its
    /// `+0x148 * +0x14c`, each clamped to `[0, 1]`.
    pub tint: [f32; 3],
    /// The element's own colour (`+0x98`, `+0x9c`, `+0xa0`), each clamped to
    /// `[0, 1]`: the plate's fourth definition colour.
    pub fill: [f32; 3],
    /// The depth scale the placement divides by (`[0x0048565c]`).
    pub scale: f32,
    /// The least depth the placement's result is held to (`[0x00485658]`).
    pub limit: f32,
}

impl WeatherPlate {
    /// The slot every plate draws in: 9, with the transparents and effects.
    pub const SLOT: crate::ViewSlot = crate::ViewSlot::Transparents;
}

/// One item of the list.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub enum EffectItem {
    Quad(EffectQuad),
    Ribbon(Ribbon),
    Particle(ParticleQuad),
    WeatherPlate(WeatherPlate),
    Billboard(Billboard),
}

impl EffectItem {
    /// The datum index the item is built from: the effect's, the
    /// particle system's, or a billboard's bitmap's.
    pub fn datum(&self) -> u16 {
        match self {
            EffectItem::Quad(q) => q.effect,
            EffectItem::Ribbon(r) => r.effect,
            EffectItem::Particle(p) => p.system,
            EffectItem::WeatherPlate(w) => w.element,
            EffectItem::Billboard(b) => b.material.bitmap as u16,
        }
    }
}

/// A view's effects, in the guest's order.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Effects {
    items: Vec<EffectItem>,
}

impl Effects {
    pub fn push(&mut self, item: EffectItem) {
        self.items.push(item);
    }

    pub fn items(&self) -> &[EffectItem] {
        &self.items
    }

    /// The weather plates, in order.
    pub fn plates(&self) -> impl Iterator<Item = &WeatherPlate> {
        self.items.iter().filter_map(|i| match i {
            EffectItem::WeatherPlate(p) => Some(p),
            _ => None,
        })
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

/// The view's effects as summary-hash words, in order: the weather
/// plates (the other items join with the effects arm).
pub(crate) fn summary_words(effects: &Effects, word: &mut dyn FnMut(u32)) {
    let plates = effects.plates().count();
    word(plates as u32);
    for p in effects.plates() {
        word(u32::from(p.element) | u32::from(p.player) << 16);
        p.window.iter().for_each(|&x| word(x as u16 as u32));
        p.bitmaps.iter().for_each(|&x| word(x));
        p.layer_scale.iter().for_each(|x| word(x.to_bits()));
        p.scroll.iter().flatten().for_each(|x| word(x.to_bits()));
        p.extent.iter().for_each(|x| word(x.to_bits()));
        p.size.iter().for_each(|x| word(x.to_bits()));
        p.tint.iter().for_each(|x| word(x.to_bits()));
        p.fill.iter().for_each(|x| word(x.to_bits()));
        word(p.scale.to_bits());
        word(p.limit.to_bits());
    }
}

impl SceneBuilder {
    /// Adds an effect item to the open view, after its effects so far.
    pub fn push_effect(&mut self, item: EffectItem) -> Result<(), BuildError> {
        let (scene, open) = self.open_mut()?;
        scene.views[open].effects.push(item);
        Ok(())
    }

    /// Adds an effect item of the world to the view it belongs to: the
    /// open view, or, when that is a first-person view, the view it was
    /// opened over (the last earlier view of the same player and guest
    /// view that is not a first-person one). The first person opens its
    /// view in the game view's late draws, before the game view's sorted
    /// effects and flares are drawn; those are the world's, drawn with the
    /// world's camera and depth, and only the first person's own rows
    /// ([`Self::push_effect`]) belong to its view.
    pub fn push_world_effect(&mut self, item: EffectItem) -> Result<(), BuildError> {
        let (scene, open) = self.open_mut()?;
        let key = scene.views[open].key;
        let view = if key.kind == ViewKind::FirstPerson {
            scene.views[..open]
                .iter()
                .rposition(|v| v.key.kind != ViewKind::FirstPerson && v.key.player == key.player && v.key.view == key.view)
                .unwrap_or(open)
        } else {
            open
        };
        scene.views[view].effects.push(item);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MATERIAL: EffectMaterial = EffectMaterial { bitmap: 0xe000_0002, image: 0, blend: 0, flags: 0, map_flags: 0 };

    fn particle(system: u16, particle: u16) -> EffectItem {
        EffectItem::Particle(ParticleQuad { system, particle, registers: [None; REGISTERS] })
    }

    #[test]
    fn effect_items_keep_the_datum_order() {
        let mut list = Effects::default();
        list.push(particle(7, 0));
        list.push(EffectItem::Ribbon(Ribbon { effect: 3, vertices: vec![0; 32], stride: 16, material: MATERIAL }));
        list.push(particle(2, 5));
        list.push(EffectItem::Quad(EffectQuad { effect: 9, vertices: vec![0; 64], stride: 16, material: MATERIAL }));
        list.push(particle(7, 1));
        // Pushed order, not sorted by datum or kind.
        let datums: Vec<u16> = list.items().iter().map(EffectItem::datum).collect();
        assert_eq!(datums, [7, 3, 2, 9, 7]);
        assert!(matches!(list.items()[1], EffectItem::Ribbon(_)));
        assert!(matches!(&list.items()[4], EffectItem::Particle(p) if p.particle == 1));
        assert_eq!(list.len(), 5);
    }

    fn plate(element: u16, player: u8) -> WeatherPlate {
        WeatherPlate {
            element,
            player,
            window: [0, 0, 640, 480],
            bitmaps: [0xe600_0001, 0, 0],
            layer_scale: [1.0; 3],
            scroll: [[0.25, 0.5]; 3],
            extent: [1.0, 2.0],
            size: [1.0; 3],
            tint: [1.0; 3],
            fill: [0.0; 3],
            scale: 1.0,
            limit: 0.0,
        }
    }

    /// A world effect drawn after the first person opened its view (the
    /// sorted effects and the flare pass of the game view's late draws)
    /// goes to the game view the first person was opened over; the first
    /// person's own rows stay in its view.
    #[test]
    fn a_world_effect_after_the_first_person_opens_lands_in_the_game_view() {
        use crate::scene::{SceneId, Stamp, ViewKey};
        let mut b = SceneBuilder::default();
        b.begin(SceneId::default());
        let other = ViewKey { kind: ViewKind::Game, player: 1, view: 1 };
        let game = ViewKey { kind: ViewKind::Game, player: 0, view: 0 };
        b.open_view(game, crate::test_camera::camera()).unwrap();
        b.open_view(other, crate::test_camera::camera()).unwrap();
        b.open_view(game, crate::test_camera::camera()).unwrap();
        b.open_view(ViewKey { kind: ViewKind::FirstPerson, ..game }, crate::test_camera::camera()).unwrap();
        let bolt = EffectItem::Ribbon(Ribbon { effect: 3, vertices: vec![0; 32], stride: 16, material: MATERIAL });
        let weapon = particle(7, 0);
        b.push_world_effect(bolt.clone()).unwrap();
        b.push_effect(weapon.clone()).unwrap();
        let s = b.seal(Stamp::default()).unwrap();
        let effects: Vec<_> = s.views.iter().map(|v| v.effects.items().to_vec()).collect();
        assert_eq!(effects, [vec![], vec![], vec![bolt.clone()], vec![weapon]], "the game view's last record takes it");
        // Without a first-person view the open view takes it.
        let mut b = SceneBuilder::default();
        b.begin(SceneId::default());
        b.open_view(game, crate::test_camera::camera()).unwrap();
        b.push_world_effect(bolt.clone()).unwrap();
        assert_eq!(b.seal(Stamp::default()).unwrap().views[0].effects.items(), [bolt]);
    }

    #[test]
    fn a_flare_reflection_reaches_the_views_frame() {
        use crate::scene::{SceneId, Stamp, ViewKey, ViewKind};
        let mut b = SceneBuilder::default();
        b.begin(SceneId::default());
        let key = ViewKey { kind: ViewKind::Game, player: 0, view: 0 };
        b.open_view(key, crate::test_camera::camera()).unwrap();
        let reflection = Billboard {
            position: [10.5, 20.0, 29.5],
            extent: [2.0, 1.0],
            turn: [1.0, 0.0],
            colour: u32::MAX,
            depth_tested: true,
            pass: BillboardPass::Reflection { secondary: 0.75 },
            material: MATERIAL,
        };
        b.push_effect(EffectItem::Billboard(reflection.clone())).unwrap();
        let s = b.seal(Stamp::default()).unwrap();
        assert_eq!(s.views[0].effects.items(), [EffectItem::Billboard(reflection)]);
    }

    #[test]
    fn a_views_plates_follow_its_effects_in_order() {
        use crate::scene::{SceneId, Stamp, ViewKey, ViewKind};
        let mut b = SceneBuilder::default();
        b.begin(SceneId::default());
        assert_eq!(b.push_effect(particle(1, 1)).unwrap_err(), BuildError::NoView);
        let key = |view| ViewKey { kind: ViewKind::Game, player: 0, view };
        b.open_view(key(0), crate::test_camera::camera()).unwrap();
        b.push_effect(EffectItem::WeatherPlate(plate(2, 0))).unwrap();
        b.push_effect(particle(5, 0)).unwrap();
        b.push_effect(EffectItem::WeatherPlate(plate(0, 1))).unwrap();
        b.open_view(key(1), crate::test_camera::camera()).unwrap();
        let s = b.seal(Stamp::default()).unwrap();
        let plates: Vec<_> = s.views[0].effects.plates().map(|p| (p.element, p.player)).collect();
        assert_eq!(plates, [(2, 0), (0, 1)]);
        assert_eq!(s.views[0].effects.len(), 3);
        assert!(s.views[1].effects.is_empty());
        assert_eq!(WeatherPlate::SLOT.number(), Some(9));
    }
}

/// What a visual effect part made, as the sim's effects phase reports it
/// (docs/engine/sim-effects/effects-parts.md): a decal, a light, a lens flare
/// or an area screen effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum PartKind {
    Decal,
    Light,
    Flare,
    /// An area screen effect (`sefc`): the post pass grades the frame by it.
    Screen,
}

/// One visual effect part created since the last scene, in creation order.
/// The sim keeps these out of guest memory, so they never reach the arena
/// hash; decals and lights are also in the guest's arrays.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct PartEvent {
    /// Creation order, from 1; never reused.
    pub seq: u64,
    pub tick: u32,
    pub kind: PartKind,
    /// The part's tag and its effect's definition tag.
    pub tag: u32,
    pub effect: u32,
    pub position: [f32; 3],
    pub direction: [f32; 3],
    pub scale: f32,
    /// The guest made it too.
    pub guest_made: bool,
}
