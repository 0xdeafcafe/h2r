//! `render.particles`' source (docs/extensions/agent/agent-api-render-checks.md,
//! "render.particles"): the particle systems of the set the game last
//! published to the frame graph (`native_render::particle_set`), with what
//! their particles hold. Computed on request, on the CPU, from the
//! published set alone (`native_render::particle_ranges`).

use agent_proto_render::{ParticleRange, RenderParticleSprite, RenderParticleSystem, RenderParticles, RenderParticlesParams};
use native_render::frame_graph::particles::drawn_by_toggle;
use native_render::particle_ranges::{self, Range};
use native_render::particle_set::{Set, System, sprite_edges};
use native_render::surface_depth::{SurfaceSource, behind_surface};

/// Systems an answer holds when the params give no limit.
const DEFAULT_LIMIT: usize = 50;

/// Registers the source with the agent.
pub fn install() {
    crate::render_agent::set_particles_source(source);
}

fn source(p: &RenderParticlesParams) -> Result<RenderParticles, String> {
    let set = native_render::particle_set::published();
    let main = render_bridge::scene_step::last()
        .and_then(|scene| crate::render_object::main_view(&scene).map(|i| (i, scene.views[i].camera.position)));
    let eye = main.map(|(_, eye)| eye);
    // The surfaces the main view's particle stage last drew with, by its
    // index in the frame's views (the frame graph's view).
    let surfaces = main.and_then(|(i, _)| u8::try_from(i).ok()).and_then(native_render::surface_depth::published);
    Ok(answer(set.as_deref().unwrap_or(&Set::default()), eye, surfaces.as_deref(), p))
}

fn range(r: Range) -> ParticleRange {
    if r.is_set() { ParticleRange { min: r.min, max: r.max } } else { ParticleRange::default() }
}

/// The systems of `set` the params keep, with their particles' ranges;
/// with the main view's `surfaces`, how many of each system's particles
/// it sees through one (`surface_depth::behind_surface`, the side test the
/// draw makes per particle on the GPU).
fn answer(set: &Set, eye: Option<[f32; 3]>, surfaces: Option<&dyn SurfaceSource>, p: &RenderParticlesParams) -> RenderParticles {
    let filter = p.filter.as_ref().map(|f| f.to_lowercase());
    let limit = p.limit.map_or(DEFAULT_LIMIT, |l| l as usize);
    let mut systems = Vec::new();
    for (index, s) in set.systems.iter().enumerate() {
        let path = s.origin.path.as_deref();
        if let Some(f) = &filter
            && !path.is_some_and(|n| n.to_lowercase().contains(f))
        {
            continue;
        }
        if systems.len() == limit {
            break;
        }
        let r = particle_ranges::ranges(s, eye);
        let live = s.births.len() as u32;
        let skipped = if live == 0 {
            Some("no particle this frame")
        } else if !drawn_by_toggle(s.blend) {
            Some("pass.particles.distortion is off")
        } else {
            None
        };
        systems.push(RenderParticleSystem {
            index: index as u32,
            prt3: path.map(str::to_owned),
            datum: format!("{:#010x}", s.origin.tag),
            template: s.origin.template.to_owned(),
            blend: format!("{:?}", s.blend),
            live,
            births: s.births.iter().filter(|b| b.age <= 0.0).count() as u32,
            drawn: skipped.is_none(),
            stage: skipped.is_none().then(|| "particles".to_owned()),
            skipped: skipped.map(str::to_owned),
            invisible: r.invisible as u32,
            size: range(r.size),
            alpha: range(r.alpha),
            colour: r.colour.map(range),
            age: range(r.age),
            normalized_age: range(r.life),
            bbox: if live == 0 { [[0.0; 3]; 2] } else { r.bbox },
            nearest: r.nearest,
            sheet: None,
            flags: None,
            sequence: None,
            origin: s.born,
            behind_surface: None,
            sprites: Vec::new(),
        });
        // First-person particles take no surface (their view is the
        // weapon's).
        if let (Some(source), Some(eye)) = (surfaces, eye.filter(|_| s.first_person.is_none())) {
            // One answer for the system at its origin, as the draw's side
            // test; one with no origin tests each particle's centre.
            let behind = match s.born {
                Some(at) => if behind_surface(source, eye, at) { s.births.len() } else { 0 },
                None => s.births.iter().filter(|b| behind_surface(source, eye, b.position)).count(),
            };
            systems.last_mut().expect("just pushed").behind_surface = Some(behind as u32);
        }
        if p.sprites == Some(true) {
            sprites_of(s, systems.last_mut().expect("just pushed"));
        }
    }
    RenderParticles {
        total: set.systems.len() as u32,
        systems,
        surface_parts: surfaces.map(|s| s.parts() as u32),
    }
}

/// `sprites`: the system's sheet, its sequence fields and its sprite table,
/// each sprite's window read at its edges (`particle_set::sprite_edges`).
/// The table is `sequences` rows of `frames` (the longest sequence); a
/// row's own count is in each sprite's `_pad[0]`.
fn sprites_of(s: &System, out: &mut RenderParticleSystem) {
    let d = &s.definition;
    let image = &s.bitmap.image;
    out.sheet = Some([image.width, image.height]);
    out.flags = Some(format!("{:#x}", d.flags));
    out.sequence = Some([i64::from(d.sequence_first), i64::from(d.sequence_pick), i64::from(d.sequences)]);
    let stride = d.frames.max(1) as usize;
    out.sprites = s
        .sprites
        .iter()
        .enumerate()
        .map(|(i, sprite)| {
            let e = sprite_edges(image, sprite.window);
            RenderParticleSprite {
                sequence: (i / stride) as u32,
                frame: (i % stride) as u32,
                frames: sprite._pad[0] as u32,
                window: sprite.window,
                registration: sprite.registration,
                texels: e.texels,
                edge: e.edge,
                edge_alpha: e.edge_alpha,
                peak: e.peak,
            }
        })
        .collect();
}

#[cfg(test)]
mod tests {
    use super::*;
    use native_render::gpu::Image;
    use native_render::particle_compute::Blend;
    use native_render::particle_set::{Origin, SpriteBitmap, System};
    use native_render::particle_system::{ColourProperty, Definition, Input, Property, Spawn};
    use std::sync::Arc;

    fn system(path: &str, blend: Blend, births: Vec<Spawn>) -> System {
        let mut d: Definition = Definition::blank();
        d.size = Property::constant(1.5);
        d.size_scale = 2.0;
        d.alpha = Property::constant(0.5);
        d.tint = [1.0; 4];
        d.colour = ColourProperty {
            input: Input::Zero as u32,
            range: Input::Zero as u32,
            modifier_input: u32::MAX,
            modifier: 0,
            curve_lo: [[0.0; 4]; 4],
            curve_hi: [[0.0; 4]; 4],
            gradient: [[0.25, 0.5, 0.75, 0.0]; 8],
        };
        System {
            origin: Origin { tag: 0xe5a0_0010, path: Some(path.to_owned()), template: "particle_additive" },
            bitmap: Arc::new(SpriteBitmap { tag: 1, image: Image::solid([255; 4]) }),
            definition: d,
            sprites: vec![],
            blend,
            births,
            first_person: None,
            born: None,
        }
    }

    fn born(at: [f32; 3], age: f32) -> Spawn {
        Spawn { position: at, age, lifetime: 4.0, ..Default::default() }
    }

    #[test]
    fn a_published_set_answers_with_its_counts_and_ranges_through_the_filter() {
        let set = Set {
            systems: vec![
                system("fx\\particles\\ripple", Blend::Additive, vec![born([0.0, 0.0, 1.0], 0.0), born([4.0, 0.0, 1.0], 2.0)]),
                system("fx\\particles\\smoke", Blend::Distortion, vec![born([9.0, 9.0, 9.0], 1.0)]),
                system("fx\\particles\\empty", Blend::Alpha, vec![]),
            ],
        };
        let all = answer(&set, Some([0.0, 0.0, 1.0]), None, &RenderParticlesParams::default());
        assert_eq!(all.total, 3);
        assert_eq!(all.systems.len(), 3);
        let r = &all.systems[0];
        assert_eq!((r.live, r.births, r.drawn), (2, 1, true));
        assert_eq!(r.stage.as_deref(), Some("particles"));
        assert_eq!((r.blend.as_str(), r.datum.as_str()), ("Additive", "0xe5a00010"));
        assert_eq!((r.size.min, r.size.max), (3.0, 3.0));
        assert_eq!((r.alpha.min, r.alpha.max), (0.5, 0.5));
        assert_eq!((r.colour[0].min, r.colour[1].max, r.colour[2].max), (0.25, 0.5, 0.75));
        assert_eq!((r.age.min, r.age.max, r.normalized_age.max), (0.0, 2.0, 0.5));
        assert_eq!(r.bbox, [[0.0, 0.0, 1.0], [4.0, 0.0, 1.0]]);
        assert_eq!(r.nearest, Some(0.0));
        assert_eq!(r.invisible, 0);
        assert_eq!(all.systems[2].skipped.as_deref(), Some("no particle this frame"));
        assert!(!all.systems[2].drawn);

        // A filter keeps matching paths, any case; the total stays the set's.
        let one = answer(&set, None, None, &RenderParticlesParams { filter: Some("SMOKE".into()), limit: None, sprites: None });
        assert_eq!((one.total, one.systems.len(), one.systems[0].index), (3, 1, 1));
        assert_eq!(one.systems[0].nearest, None, "no camera, no distance");
        let capped = answer(&set, None, None, &RenderParticlesParams { filter: None, limit: Some(2), sprites: None });
        assert_eq!(capped.systems.len(), 2);
        assert!(capped.systems.iter().all(|s| s.sprites.is_empty() && s.sheet.is_none()), "no sprites unasked");
    }

    /// `sprites` answers the sheet and each sprite's window, sequence place
    /// and edges: a sheet lit to its edges reads 1 on every edge.
    #[test]
    fn sprites_answer_each_window_and_its_edges() {
        use native_render::particle_system::Sprite;
        let mut s = system("fx\\particles\\energy", Blend::Additive, vec![born([0.0; 3], 0.0)]);
        s.definition.frames = 2;
        s.definition.sequences = 1;
        let sprite = |u0: f32, u1: f32| Sprite { window: [u0, u1, 0.0, 1.0], registration: [0.25, 0.5], _pad: [2.0, 0.0] };
        s.sprites = vec![sprite(0.0, 0.5), sprite(0.5, 1.0)];
        let set = Set { systems: vec![s] };
        let r = answer(&set, None, None, &RenderParticlesParams { sprites: Some(true), ..Default::default() });
        let sys = &r.systems[0];
        assert_eq!(sys.sheet, Some([1, 1]), "the solid test bitmap");
        assert_eq!(sys.sprites.len(), 2);
        let second = &sys.sprites[1];
        assert_eq!((second.sequence, second.frame, second.frames), (0, 1, 2));
        assert_eq!(second.window, [0.5, 1.0, 0.0, 1.0]);
        assert_eq!(second.texels, [0, 0, 0, 0], "a 1x1 sheet's one texel");
        assert_eq!(second.edge, [1.0; 4]);
    }
    /// A glass floor at height 0 under the main view: a particle whose
    /// centre the eye sees through it counts as behind the surface, one
    /// above it does not, a first-person system takes no surface, and the
    /// answer carries the surface's part count.
    #[test]
    fn particles_seen_through_a_surface_count_behind_it() {
        use native_render::surface_depth::Surfaces;
        struct Floor;
        impl SurfaceSource for Floor {
            fn surfaces(&self) -> Option<Surfaces> {
                None
            }
            fn triangles(&self, each: &mut dyn FnMut([[f32; 3]; 3])) {
                each([[-10.0, -10.0, 0.0], [10.0, -10.0, 0.0], [10.0, 10.0, 0.0]]);
                each([[-10.0, -10.0, 0.0], [10.0, 10.0, 0.0], [-10.0, 10.0, 0.0]]);
            }
            fn parts(&self) -> usize {
                1
            }
        }
        let smoke = system("fx\\particles\\smoke", Blend::Additive, vec![born([0.0, 0.0, -0.5], 0.0), born([1.0, 0.0, 0.5], 0.0)]);
        let mut held = system("fx\\particles\\held", Blend::Additive, vec![born([0.0, 0.0, -0.5], 0.0)]);
        held.first_person = Some(0);
        // A detonation born on the glass scatters centres both sides of
        // it: the system answers by its origin, all in front.
        let mut blast = system("fx\\particles\\blast", Blend::Additive, vec![born([0.0, 0.0, -0.5], 0.0), born([1.0, 0.0, 0.5], 0.0)]);
        blast.born = Some([0.0, 0.0, 0.0]);
        // Born under the glass: every particle behind it.
        let mut under = blast.clone();
        under.born = Some([0.0, 0.0, -1.0]);
        let set = Set { systems: vec![smoke, held, blast, under] };
        let r = answer(&set, Some([0.0, 0.0, 2.0]), Some(&Floor), &RenderParticlesParams::default());
        assert_eq!(r.surface_parts, Some(1));
        assert_eq!(r.systems[0].behind_surface, Some(1), "no origin: the one centre under the floor");
        assert_eq!(r.systems[1].behind_surface, None, "first person takes no surface");
        assert_eq!((r.systems[2].origin, r.systems[2].behind_surface), (Some([0.0, 0.0, 0.0]), Some(0)), "born on the glass");
        assert_eq!(r.systems[3].behind_surface, Some(2), "born under it");
        let none = answer(&set, Some([0.0, 0.0, 2.0]), None, &RenderParticlesParams::default());
        assert_eq!((none.surface_parts, none.systems[0].behind_surface), (None, None));
    }
}
