//! `theater_state::particles::EffectDefs` from the map's tags in the game
//! process (docs/game/theater.md, "Playing the state track").
//!
//! The map's tags are guest memory: the tag table at `[0x4e3b44]` (16-byte
//! records, the tag's data at `+8`). [`Tags`] reads that memory as the
//! stepper's [`Retail`] space, and [`MapEffects`] reads the effect tag's
//! event and system blocks through it:
//!
//! ```text
//! effe data   +0x14 count, +0x18 events (0x38 each)
//!   event     +0x08/+0x0c duration bounds, +0x30 count, +0x34 systems (0x38 each)     first event only
//!   system    +0x04 particle tag, +0x16 flags, +0x30 count, +0x34 emitters (0xb8 each)
//! prt3 data   the interface (0x137bd0) objects, answered by `Interface`
//! ```
//!
//! What it does not answer is named: the effect's later events (the event
//! clock `0x17add0` times them), the particles'
//! looks (the particle tag's size, colour and bitmap properties, drawn by
//! the renderer's own effect materials; [`Looks`] come from the caller),
//! and the particle tags' interface objects, which are the guest's
//! singletons (`0x137bd0`): a child system or a birth event names a tag
//! this reads only through [`Interfaces`]. The effect's locations
//! ([`EffectDefs::locations`]) are `super::effect_markers`'s answer over
//! the same tags, which [`MapEffects`] keeps one per `(effect, object)`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use guest_layout::memory::GuestMemory;
use sim_effects::particle::records::Particle;
use sim_effects::particle::shape::Retail;
use sim_effects::particle::stepper::{EventSpan, Interface, StartLocation, SystemSpec};
use theater_state::particles::{EffectDefs, Looks, SystemDef};

/// The tag table's pointer (`[0x4e3b44]`).
const TAGS: u32 = 0x004e_3b44;
/// The guest's memory as the stepper's retail space: the image and the
/// tag data. An unmapped address reads 0, as a flat space would.
pub struct Tags<'a>(pub &'a dyn GuestMemory);

impl Retail for Tags<'_> {
    fn byte(&self, at: u32) -> u8 {
        self.0.u8(at).unwrap_or(0)
    }
    fn word(&self, at: u32) -> u32 {
        self.0.u32(at).unwrap_or(0)
    }
}

impl Tags<'_> {
    /// The data of tag `tag` (its datum's index selects the record).
    pub fn data(&self, tag: u32) -> Option<u32> {
        let table = self.word(TAGS);
        let at = table.checked_add((tag & 0xffff).checked_mul(0x10)?)?.checked_add(8)?;
        Some(self.word(at)).filter(|&d| d != 0)
    }
}

/// The particle tags' interface objects: the group, birth event and child
/// entries of a particle tag. The guest holds them as singletons it points
/// at the tag (`0x137bd0`); the caller answers from the same data.
pub trait Interfaces {
    fn interface(&self, tag: u32) -> Option<Interface>;
    /// The rest query of the particle's tag.
    fn rest_query(&self, particle: &Particle) -> bool;
    /// How a particle tag's particles look.
    fn looks(&self, particle_tag: u32) -> Option<Looks>;
}

/// The effect tags' particle systems, read once per tag from the map's
/// tag memory.
pub struct MapEffects<'a, I: Interfaces> {
    tags: Tags<'a>,
    interfaces: I,
    cache: Mutex<HashMap<u32, Option<Arc<[SystemDef]>>>>,
    /// `(effect, object)` → the marker locations, read once like `cache`:
    /// a seek's replay asks the same pairs again.
    location_cache: Mutex<HashMap<(u32, u32), Option<Arc<[StartLocation]>>>>,
}

impl<'a, I: Interfaces> MapEffects<'a, I> {
    pub fn new(mem: &'a dyn GuestMemory, interfaces: I) -> Self {
        Self {
            tags: Tags(mem),
            interfaces,
            cache: Mutex::new(HashMap::new()),
            location_cache: Mutex::new(HashMap::new()),
        }
    }

    /// The first event's systems of effect tag `tag`; `None` for a tag
    /// with no data or no events.
    fn read(&self, tag: u32) -> Option<Arc<[SystemDef]>> {
        let r = &self.tags;
        let data = r.data(tag)?;
        if (r.word(data.wrapping_add(0x14)) as i32) <= 0 {
            return None;
        }
        let event = r.word(data.wrapping_add(0x18));
        // The event's duration bounds (`+8`, `+0xc`): the systems tick for it.
        let span = EventSpan { lo: f32::from_bits(r.word(event.wrapping_add(8))), hi: f32::from_bits(r.word(event.wrapping_add(0xc))) };
        let count = r.word(event.wrapping_add(0x30)) as i32;
        let systems = r.word(event.wrapping_add(0x34));
        let defs = (0..count.max(0) as u32)
            .map(|i| {
                let entry = systems.wrapping_add(0x38 * i);
                let particle = r.word(entry.wrapping_add(4));
                let tag_data = r.data(particle).unwrap_or(0);
                let spec = SystemSpec::from_entry(r, entry, tag_data, Some(span));
                let looks = self.interfaces.looks(particle);
                SystemDef { looks: spec.emitters.iter().filter_map(|_| looks).collect(), spec }
            })
            .collect::<Vec<_>>();
        Some(defs.into())
    }
}

impl<I: Interfaces> EffectDefs for MapEffects<'_, I> {
    fn systems(&self, tag: u32) -> Option<Arc<[SystemDef]>> {
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        cache.entry(tag).or_insert_with(|| self.read(tag)).clone()
    }

    fn retail(&self) -> &dyn Retail {
        &self.tags
    }

    fn child(&self, entry: u32) -> Option<SystemSpec> {
        let r = &self.tags;
        let particle = r.word(entry.wrapping_add(4));
        Some(SystemSpec::from_entry(r, entry, r.data(particle).unwrap_or(0), None))
    }

    fn interface(&self, tag: u32) -> Option<Interface> {
        self.interfaces.interface(tag)
    }

    fn rest_query(&self, particle: &Particle) -> bool {
        self.interfaces.rest_query(particle)
    }

    /// The effect's marker locations on the object: `effect_markers`'
    /// answer over the same tags, read once per `(effect, object)` pair.
    fn locations(&self, effect: u32, object_tag: u32) -> Option<Vec<StartLocation>> {
        let mut cache = self
            .location_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        cache
            .entry((effect, object_tag))
            .or_insert_with(|| {
                super::effect_markers::locations(&self.tags, effect, object_tag).map(Into::into)
            })
            .as_ref()
            .map(|l| l.to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// Memory as sparse words.
    #[derive(Default)]
    struct Words(BTreeMap<u32, u32>);

    impl GuestMemory for Words {
        fn read(&self, addr: u32, buf: &mut [u8]) -> Result<(), guest_layout::memory::MemFault> {
            for (i, b) in buf.iter_mut().enumerate() {
                let a = addr + i as u32;
                let w = self.0.get(&(a & !3)).copied().unwrap_or(0);
                *b = (w >> (8 * (a & 3))) as u8;
            }
            Ok(())
        }
        fn write(&mut self, _: u32, _: &[u8]) -> Result<(), guest_layout::memory::MemFault> {
            Ok(())
        }
    }

    struct None_;
    impl Interfaces for None_ {
        fn interface(&self, _: u32) -> Option<Interface> {
            None
        }
        fn rest_query(&self, _: &Particle) -> bool {
            false
        }
        fn looks(&self, _: u32) -> Option<Looks> {
            None
        }
    }

    /// Effect tag 1 with one event of two systems of three and one emitters.
    fn memory() -> Words {
        let mut m = Words::default();
        let (table, effe, events, systems, blocks) = (0x1000, 0x2000, 0x3000, 0x4000, 0x5000);
        m.0.insert(TAGS, table);
        m.0.insert(table + 0x10 + 8, effe);
        m.0.insert(effe + 0x14, 1);
        m.0.insert(effe + 0x18, events);
        m.0.insert(events + 8, 2.0f32.to_bits());
        m.0.insert(events + 0xc, 2.0f32.to_bits());
        m.0.insert(events + 0x30, 2);
        m.0.insert(events + 0x34, systems);
        for (i, emitters) in [3u32, 1].into_iter().enumerate() {
            let entry = systems + 0x38 * i as u32;
            m.0.insert(entry + 0x30, emitters);
            m.0.insert(entry + 0x34, blocks + 0x400 * i as u32);
        }
        m
    }

    #[test]
    fn an_effect_tags_first_event_gives_its_systems_and_their_emitters() {
        let m = memory();
        let defs = MapEffects::new(&m, None_);
        let systems = defs.systems(1).expect("tag 1 has an event");
        assert_eq!(systems.len(), 2);
        assert_eq!(systems[0].spec.emitters.len(), 3);
        assert_eq!(systems[1].spec.emitters.len(), 1);
        assert_eq!(systems[0].spec.emitters[1].params, 0x5000 + 0xb8);
        assert_eq!(systems[0].spec.span, Some(EventSpan { lo: 2.0, hi: 2.0 }));
        assert_eq!(systems[1].spec.span, systems[0].spec.span);
        // The answer is kept: the same slice again.
        assert!(Arc::ptr_eq(&systems, &defs.systems(1).unwrap()));
    }

    #[test]
    fn a_tag_with_no_data_is_not_answered() {
        let m = memory();
        let defs = MapEffects::new(&m, None_);
        assert!(defs.systems(9).is_none());
    }
}
