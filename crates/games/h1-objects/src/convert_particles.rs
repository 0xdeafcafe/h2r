//! The converter's side of [`crate::particles`]: Halo 1 contrails (and
//! particles) built from the definitions, each once. A child of `convert`,
//! for the converter's caches.

use h1_map::Tag;
use h1_assets::models::Converted;
use map::{FourCC, TagId};

use super::Converter;
use crate::Result;
use crate::particles::{
    self, H1Contrail, H1PartDraw, H1PartPhysics, H1Particle, H1ParticleState, H1ParticleType, PartLook,
};

impl Converter<'_> {
    pub(super) fn source_point_physics(&mut self, id: h1_map::TagId) -> Result<Option<TagId>> {
        if id.is_none() {
            return Ok(None);
        }
        let source = self.h1_tag(id)?;
        let bytes = crate::h1::tag_bytes(self.h1, source, b"pphy", 0x34)?;
        if let Some(id) = self.done.get(&source.id.0) {
            return Ok(Some(*id));
        }
        let root = particles::point_physics(bytes)?;
        self.cached(source, Converted { group: FourCC(*b"pphy"), root, raw: vec![] }).map(Some)
    }

    /// A Halo 1 contrail as a Halo 2 `cont` ([`particles::contrail`]), its
    /// bitmap converted with `h1bitmaps`. Converted once.
    pub fn contrail(&mut self, tag: &Tag) -> Result<TagId> {
        if let Some(id) = self.done.get(&tag.id.0) {
            return Ok(*id);
        }
        let c = H1Contrail::read(self.h1, tag)?;
        let rep = Self::report(tag, "none: rebuilt from tags::defs");
        let bitmap = self.source_bitmap(c.bitmap)?;
        let mut physics = Vec::with_capacity(c.points.len());
        for point in &c.points {
            let r = h1_map::TagRef::read(point, 0x10)
                .ok_or(crate::Error::Truncated("contrail point physics"))?;
            physics.push(self.source_point_physics(r.id)?);
        }
        let root = particles::contrail(&c, bitmap, &physics)?;
        self.tree.reports.push(rep);
        let id = self.tree.push(
            &tag.name,
            Converted {
                group: FourCC(*b"cont"),
                root,
                raw: Vec::new(),
            },
        );
        self.done.insert(tag.id.0, id);
        Ok(id)
    }
}

impl Converter<'_> {
    /// A Halo 1 particle as a Halo 2 `prt3` ([`particles::particle`]): the
    /// stem its blend function names, its bitmap (`h1bitmaps`), its
    /// collision and death effects. `None` when the base has no particle
    /// role or none of the particle stems. Converted once.
    pub fn particle(&mut self, tag: &Tag) -> Result<Option<TagId>> {
        if let Some(id) = self.done.get(&tag.id.0) {
            return Ok(Some(*id));
        }
        let p = H1Particle::read(self.h1, tag)?;
        let look = self.part_look(tag, &p)?;
        let got = self.particle_of(tag, &tag.name, &p, look)?;
        if let Some(id) = got {
            self.done.insert(tag.id.0, id);
        }
        Ok(got)
    }

    /// The `prt3` look of `part` `tag` ([`H1PartDraw::look`]): its size
    /// over the life the emitter gives it, in proportion to its first
    /// sprites ([`particles::sprite_scale`]), and its death at rest.
    pub fn part_look(&mut self, tag: &Tag, p: &H1Particle) -> Result<PartLook> {
        let draw = H1PartDraw::read(self.h1, tag)?;
        let sprite = match p.bitmap {
            Some(id) => {
                let bm = h1_map::bitmap::Bitmap::read(self.h1, self.h1_tag(id)?)?;
                let widths: Vec<u16> = bm.images.iter().map(|i| i.width).collect();
                let (first, count) = p.sequence_range();
                particles::sprite_scale(
                    &bm.sequences,
                    &widths,
                    first,
                    count,
                    draw.pixel_scale,
                    p.flags & particles::RANDOM_FIRST_FRAME != 0,
                )
            }
            None => 1.0,
        };
        let life = self.particle_life(p)?;
        Ok(draw.look(life, p.lifespan, sprite))
    }

    /// [`particles::sprite_pixels`] of Halo 1 particle `p`: the longest
    /// side of the largest sprite among the sequences it picks, `None`
    /// when Halo 1 draws it not at all (no bitmap, or no sprite there).
    pub fn particle_sprite_pixels(&mut self, p: &H1Particle) -> Result<Option<f32>> {
        let Some(id) = p.bitmap else { return Ok(None) };
        let bm = h1_map::bitmap::Bitmap::read(self.h1, self.h1_tag(id)?)?;
        let widths: Vec<u16> = bm.images.iter().map(|i| i.width).collect();
        let (first, count) = p.sequence_range();
        Ok(particles::sprite_pixels(&bm.sequences, &widths, first, count))
    }

    /// [`particles::particle_life`] of Halo 1 particle `p`: the seconds
    /// Halo 1 shows it, its bitmap's sprite counts read.
    pub fn particle_life(&mut self, p: &H1Particle) -> Result<f32> {
        let sprites: Vec<usize> = match p.bitmap {
            Some(id) => h1_map::bitmap::Bitmap::read(self.h1, self.h1_tag(id)?)?
                .sequences
                .iter()
                .map(|s| s.sprites.len())
                .collect(),
            None => Vec::new(),
        };
        Ok(particles::particle_life(p, &sprites))
    }

    fn particle_bitmap(&mut self, id: h1_map::TagId) -> Result<((TagId, u16, u16), usize)> {
        let t = self.h1_tag(id)?;
        let bm = h1_map::bitmap::Bitmap::read(self.h1, t)?;
        let image = bm.images.first().ok_or_else(|| {
            h1_convert::Error::no_rebuild(
                &self.h1.header().name,
                &t.name,
                "particle bitmap has no images",
            )
        })?;
        Ok((
            (
                self.source_bitmap(Some(id))?.expect("source bitmap"),
                image.width,
                image.height,
            ),
            bm.sequences.len(),
        ))
    }

    /// The `prt3` of particle `p` (from `tag`: a `part`, or a `pctl` whose
    /// particle state `p` stands for), pushed as `name`. Not cached.
    pub(super) fn particle_of(
        &mut self,
        tag: &Tag,
        name: &str,
        p: &H1Particle,
        look: PartLook,
    ) -> Result<Option<TagId>> {
        if self.particle_shaders.is_none() {
            self.particle_shaders = Some(particles::particle_shaders(self.base)?);
        }
        use h1_convert::shad::program::{glass, particle_vertex};
        let mut rep = Self::report(tag, "none: rebuilt from tags::defs");
        rep.source = name.to_owned();
        let source = self.h1;
        let fail = |why: String| h1_convert::Error::no_rebuild(&source.header().name, name, why);
        let (mut want, proven) = particles::particle_stem(p.blend);
        if !proven {
            return Err(fail(format!("no particle program for blend {}", p.blend)).into());
        }
        let rebuilt = glass::ParticleBlend::from_source(p.blend);
        let mut mask = None;
        // Halo 2's `prt3 +4` classes are Halo 1's three orientations
        // (particles.rs, "Particle orientation").
        let orientation = p.orientation;
        if orientation > 2 {
            return Err(fail(format!("unsupported particle orientation {orientation}")).into());
        }
        if let Some(blend) = rebuilt {
            if p.bitmap.is_none() {
                return Err(fail(format!("particle blend {} has no primary bitmap", p.blend)).into());
            }
            let m = particles::Mask::read(source, tag)?;
            let data = source.tag_data(tag)?;
            let fade = u16::from_le_bytes(data[0xdc..0xde].try_into().unwrap());
            if fade != 0 && orientation != 0 {
                return Err(fail(format!("unsupported particle angular fade {fade}")).into());
            }
            if orientation > 1 {
                return Err(fail(format!(
                    "unsupported particle orientation {orientation}"
                ))
                .into());
            }
            let coordinates = m.map_or(glass::ParticleCoordinates::Primary, |m| m.coordinates);
            want = blend.stem(coordinates);
            if !self
                .particle_shaders
                .as_ref()
                .unwrap()
                .iter()
                .any(|s| s.name == want)
            {
                let vertex = if m.is_some() {
                    self.program_tag(
                        want,
                        b"vrtx",
                        particle_vertex::build(coordinates == glass::ParticleCoordinates::Screen)?,
                    )
                } else {
                    self.base
                        .find(b"vrtx", glass::PARTICLE_VERTEX)
                        .ok_or_else(|| fail(format!("missing {}", glass::PARTICLE_VERTEX)))?
                };
                let pass = self.program_tag(
                    want,
                    b"spas",
                    glass::particle_pass(vertex, coordinates, blend)?,
                );
                let template = glass::particle_graph(pass, coordinates);
                let stem = self.program_tag(want, b"stem", glass::particle_template(&template)?);
                let mut vectors = vec![[1., 1., 0., 0.], [0., 0., 0., 1.]];
                if m.is_some() {
                    vectors.push([1., 1., 0., 0.]);
                }
                self.particle_shaders
                    .as_mut()
                    .unwrap()
                    .push(particles::ParticleShader {
                        name: want.to_string(),
                        stem,
                        template,
                        colors: vec![],
                        vectors,
                    });
            }
            if let Some(m) = m {
                mask = Some(m.bind(self.particle_bitmap(m.bitmap)?.0));
            }
        }
        let shader = self
            .particle_shaders
            .as_ref()
            .unwrap()
            .iter()
            .find(|s| s.name == want)
            .cloned()
            .ok_or_else(|| fail(format!("missing particle program {want}")))?;
        let bitmap = p.bitmap.map(|id| self.particle_bitmap(id)).transpose()?;
        let mut particle = p.clone();
        if rebuilt.is_some() {
            let total = bitmap.expect("checked primary bitmap").1;
            let (first, count) = particles::sprite_sequences(p.sequences, total)
                .ok_or_else(|| fail("unsupported particle sprite sequence phases".into()))?;
            particle.sequences = [first, count, 0, 0];
        }
        let bitmap = bitmap.map(|(binding, _)| binding);
        let effect = |c: &mut Self,
                      id: Option<h1_map::TagId>,
                      rep: &mut super::ObjectReport|
         -> Result<Option<(FourCC, TagId)>> {
            let Some(id) = id else { return Ok(None) };
            let t = c.h1_tag(id)?;
            let group = FourCC(t.group.0.to_be_bytes());
            let id = match &group.0 {
                b"effe" => c.effect(t)?,
                b"snd!" => c.sound(t, rep)?,
                _ => {
                    return Err(h1_convert::Error::no_rebuild(
                        &c.h1.header().name,
                        &t.name,
                        "particle event group",
                    )
                    .into());
                }
            };
            Ok(Some((group, id)))
        };
        let collision = effect(self, p.collision_effect, &mut rep)?;
        let death = effect(self, p.death_effect, &mut rep)?;
        rep.no_home.push("Lifespan, radius, frame animation, physics, contact deterioration, minimum size and fade sizes belong to the emitter; the radius animation is the size over the life".into());
        if rebuilt.is_none() {
            rep.no_home
                .push("Particle secondary map is not carried".into());
        }
        let (root, roles) = crate::provenance::capture(|| {
            particles::particle_with_mask(
                &particle,
                &shader,
                bitmap,
                mask,
                orientation,
                collision,
                death,
                look,
            )
        });
        let root = root?;
        self.tree.reports.push(rep);
        let id = self.tree.push(
            name,
            Converted {
                group: FourCC(*b"prt3"),
                root,
                raw: Vec::new(),
            },
        );
        self.tree.note_roles(id, roles);
        Ok(Some(id))
    }
}

impl Converter<'_> {
    /// The built `effe` root of Halo 1 effect `tag` with each event's Halo 1
    /// particles as particle systems ([`particles::particle_system`]): those
    /// whose `part` converts. An event that gains particle systems and is
    /// shorter than a tick lasts a tick. Unchanged when none converts.
    pub(super) fn effect_particle_systems(
        &mut self,
        tag: &Tag,
        h1_effect: &crate::h1::Effect,
        events: &[particles::ParticleEvent],
        root: map::build::Block,
        rep: &mut super::ObjectReport,
    ) -> Result<map::build::Block> {
        // Halo 1 particle systems (`pctl` parts) per event: tag and location.
        let pctl = h1_map::Group::new(b"pctl");
        let on_markers = crate::rebuild::effect_place(&h1_effect.locations) == crate::rebuild::EffectPlace::Object;
        let systems_of: Vec<Vec<(h1_map::TagId, i16, u16)>> = h1_effect
            .events
            .iter()
            .map(|ev| {
                ev.parts
                    .iter()
                    .filter(|p| p.group == pctl)
                    .filter_map(|p| Some((p.reference?, p.location, p.create_in)))
                    .collect()
            })
            .collect();
        let total: usize =
            events.iter().map(|e| e.1.len()).sum::<usize>() + systems_of.iter().map(Vec::len).sum::<usize>();
        if total == 0 {
            return Ok(root);
        }
        let d = tags::defs::Defs::builtin()
            .group(FourCC(*b"effe"))
            .ok_or_else(|| crate::Error::Invalid("no effe definition".into()))?;
        let inv = |e: tags::defs::DefError| crate::Error::Invalid(e.to_string());
        let mut r = tags::defs::from_built(d, &root).map_err(inv)?;
        let Some(tags::defs::Val::Block(mut evs)) = r.at("events").cloned() else {
            return Ok(root);
        };
        let mut made = 0usize;
        let mut spriteless = 0usize;
        for (k, (duration, list)) in events.iter().enumerate() {
            let ev = evs.get_mut(k).ok_or_else(|| {
                h1_convert::Error::no_rebuild(
                    &self.h1.header().name,
                    &tag.name,
                    format!("missing output event {k}"),
                )
            })?;
            let d = (duration[0] + duration[1]) * 0.5;
            let mut systems: Vec<(tags::defs::Record, u16)> = Vec::new();
            for p in list {
                let Some(source) = p.particle else { continue };
                let t = self.h1_tag(source)?;
                // Halo 1 draws a particle with no sprite not at all
                // (particles.rs, "A particle with no sprite draws nothing").
                if self.particle_sprite_pixels(&H1Particle::read(self.h1, t)?)?.is_none() {
                    spriteless += 1;
                    continue;
                }
                let id = self.particle(t)?.ok_or_else(|| {
                    h1_convert::Error::no_rebuild(
                        &self.h1.header().name,
                        &t.name,
                        "missing particle definition",
                    )
                })?;
                let mut h = H1Particle::read(self.h1, t)?;
                let lifespan = h.lifespan;
                // Halo 1 shows it until its sprites have played, at most
                // its lifespan (particles.rs, "Particle life").
                h.lifespan = [self.particle_life(&h)?; 2];
                // Halo 1's point physics: drag, buoyancy, collision and
                // death by medium, the drag radius animated over the life
                // (particles.rs, `H1PartPhysics`).
                let physics = H1PartPhysics::read(self.h1, t)?;
                let movement = match physics.physics {
                    Some(pphy) => Some(self.point_movement(
                        pphy,
                        physics.type_flags(),
                        physics.radius(p.radius, h.lifespan[0], lifespan),
                    )?),
                    None => None,
                };
                systems.push((particles::particle_system_with_movement(p, &h, id, d, movement)?, p.camera));
            }
            for (id, location, create_in) in systems_of.get(k).into_iter().flatten() {
                let t = self.h1_tag(*id)?;
                for (ty, states) in self.particle_types(t)? {
                    for (prt3, state) in states {
                        // As the attached systems' states
                        // ([`Self::attached_particle_system`]).
                        let movement = match state.physics.or(ty.default_physics) {
                            Some(pphy) => Some(self.point_movement(
                                pphy,
                                ty.flags,
                                [state.collision_radius_scale * ty.particle_radius; 2],
                            )?),
                            None => None,
                        };
                        // The part's creation medium as the system's
                        // environment (D, as `Converter::effect` reads
                        // Halo 1's 1 as "air only").
                        let mut effect = state.as_effect_particle(ty.initial_count, *location);
                        effect.environment = *create_in;
                        // The type's creation physics (explosion or jet,
                        // `0x0010f2d0`, `0x0010f150`) scatters the burst
                        // as the attached systems' does; without it every
                        // particle is made still at the part's location
                        // (particles.rs, "Particle creation physics").
                        systems.push((particles::particle_system_scaled(
                            &effect,
                            &state.as_particle(),
                            prt3,
                            d,
                            movement,
                            ty.size_scale(),
                            ty.initial_birth,
                        )?, 0));
                    }
                }
            }
            if systems.is_empty() {
                continue;
            }
            // An effect placed on the object's markers (a weapon's fire)
            // gets a first-person copy of each system on the flagged
            // location of the first-person model.
            let systems: Vec<tags::defs::Record> = if on_markers {
                particles::first_person_pairs(systems)?
            } else {
                systems.into_iter().map(|(s, _)| s).collect()
            };
            made += systems.len();
            ev.set("particle_systems", tags::defs::Val::Block(systems)).map_err(inv)?;
            if duration[1] < particles::TICK {
                ev.set("duration_bounds", tags::defs::Val::floats(&[particles::TICK; 2])).map_err(inv)?;
            }
        }
        if spriteless != 0 {
            rep.no_home.push(format!(
                "{spriteless} particles left out: their bitmap has no sprite in their sequences, so Halo 1 draws them not at all"
            ));
        }
        if made == 0 {
            return Ok(root);
        }
        rep.no_home.push(format!(
            "{made} particles and particle-system states as particle systems (count, lifespan cut to the sprite animation, speed, cone, size and its animation over the life, fade-in and fade-out, first-sprite size, tint, alpha, orientation, direction, offset, environment, death at rest and point physics; distribution radius, angular velocity, sprite animation, minimum and fade sizes and state sequences not carried)"
        ));
        r.set("events", tags::defs::Val::Block(evs)).map_err(inv)?;
        tags::defs::to_built(d, &r, &mut |_| None).map_err(inv)
    }
}

pub(super) type ParticleTypes = Vec<(H1ParticleType, Vec<(TagId, H1ParticleState)>)>;

impl Converter<'_> {
    /// A Halo 1 `pctl`'s lasting particle states that draw a sprite, with
    /// their converted `prt3` and the type's initial count. Used by
    /// one-shot effects.
    pub fn particle_system_states(
        &mut self,
        tag: &Tag,
    ) -> Result<Vec<(TagId, H1ParticleState, u16)>> {
        Ok(self
            .particle_types(tag)?
            .into_iter()
            .flat_map(|(ty, states)| {
                states
                    .into_iter()
                    .map(move |(id, state)| (id, state, ty.initial_count))
            })
            .collect())
    }

    /// The `pmov` carrying Halo 1 point physics `pphy` for particles with
    /// death flags `type_flags` (`h1_tags::attachment::KILL_*`) and drag
    /// radius `radius` at birth and at the end of the life
    /// ([`crate::particle_movement::Halo1Physics::movement_over_life`]).
    /// Named under the `pphy`'s path by its flags and radius bits (and the
    /// end's when it grows), so one set of values is one tag on every map.
    /// Converted once.
    fn point_movement(&mut self, pphy: h1_map::TagId, type_flags: u32, radius: [f32; 2]) -> Result<TagId> {
        let source = self.h1_tag(pphy)?;
        let key = (source.id.0, type_flags, radius[0].to_bits(), radius[1].to_bits());
        if let Some(id) = self.point_movements.get(&key) {
            return Ok(*id);
        }
        let mut name = format!("{}\\movement_{type_flags:x}_{:08x}", source.name, radius[0].to_bits());
        if radius[1] != radius[0] {
            name.push_str(&format!("_{:08x}", radius[1].to_bits()));
        }
        let root = crate::particle_movement::Halo1Physics::read(self.h1, pphy)?
            .movement_over_life(type_flags, radius)?;
        let id = self.tree.push(
            &name,
            Converted {
                group: FourCC(*b"pmov"),
                root,
                raw: Vec::new(),
            },
        );
        self.point_movements.insert(key, id);
        Ok(id)
    }

    fn particle_types(&mut self, tag: &Tag) -> Result<ParticleTypes> {
        if let Some(v) = self.pctl_done.get(&tag.id.0) {
            return Ok(v.clone());
        }
        let mut out = Vec::new();
        for mut ty in particles::particle_system_types(self.h1, tag)? {
            let mut states = Vec::new();
            // A state that draws no sprite is left out, as Halo 1 draws
            // it not at all (particles.rs, "A particle with no sprite
            // draws nothing").
            for st in std::mem::take(&mut ty.states)
                .into_iter()
                .filter(|s| s.lasts() && s.draws())
            {
                let name = format!("{}\\{}\\{}", tag.name, ty.name, st.name);
                // The state shows in its window of the particle's state
                // sequence (docs/games/h1/objects/rebuild-effects.md, "Particle
                // state sequence").
                let look = PartLook { fade: st.window.and_then(|w| w.fade()), ..PartLook::default() };
                if let Some(id) = self.particle_of(tag, &name, &st.as_particle(), look)? {
                    states.push((id, st));
                }
            }
            out.push((ty, states));
        }
        self.pctl_done.insert(tag.id.0, out.clone());
        Ok(out)
    }

    /// The object dispatcher builds effects but has no pctl branch. Use an
    /// effect with a marker location and a loop over the source emitters.
    pub(super) fn attached_particle_system(
        &mut self,
        tag: &Tag,
        marker: &str,
    ) -> Result<Vec<TagId>> {
        let key = (tag.id.0, marker.to_owned());
        if let Some(ids) = self.attached_particles.get(&key) {
            return Ok(ids.clone());
        }
        let mut ids = Vec::new();
        for (ty, states) in self.particle_types(tag)? {
            if ty.initial_count == 0
                && !ty
                    .emitter_states
                    .iter()
                    .any(|s| s.particles_per_second > 0.0)
            {
                continue;
            }
            let name = format!("{}\\{}\\attached_{marker}", tag.name, ty.name);
            let mut particles = Vec::new();
            for (index, (particle, source)) in states.into_iter().enumerate() {
                let movement = if let Some(physics) = source.physics.or(ty.default_physics) {
                    let p = crate::particle_movement::Halo1Physics::read(self.h1, physics)?;
                    let root =
                        p.movement(ty.flags, source.collision_radius_scale * ty.particle_radius)?;
                    Some(self.tree.push(
                        &format!("{name}\\movement_{index}"),
                        Converted {
                            group: FourCC(*b"pmov"),
                            root,
                            raw: Vec::new(),
                        },
                    ))
                } else {
                    None
                };
                particles.push(particles::AttachmentParticle {
                    tag: particle,
                    source,
                    movement,
                });
            }
            let root = particles::attached_particle_effect(&ty, &particles, marker);
            if let Some(root) = root? {
                let id = self.tree.push(
                    &name,
                    Converted {
                        group: FourCC(*b"effe"),
                        root,
                        raw: Vec::new(),
                    },
                );
                ids.push(id);
            }
        }
        self.attached_particles.insert(key, ids.clone());
        Ok(ids)
    }
}
