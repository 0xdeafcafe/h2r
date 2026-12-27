//! The state track's capture: one [`Frame`] a tick, read from sim-state's
//! typed views at tick end on the game thread (the views' rule), so it sees
//! the tick's final objects, players and events.
//!
//! The effect and sound starts are the rows the effects and sound tables
//! gained since the frame before: a row's handle is new when the table did
//! not hold it at the last capture. Each start carries what it was made
//! from: its tag, the object it rides and that object's place, and the
//! random stream's two words at the tick's end (an effect) or the
//! instance's own draws (a sound).

use std::collections::BTreeSet;

use film::state::{
    Anim, Channel, EffectStart, Event, Frame, MAX_NODES, NONE, Node, Object, Player, SoundStart, Transform, Unit,
    Vitality,
};
use guest_layout::{Datum, Fault, Mem, Off};
use sim_effects::table::EffectTable;
use sim_sound::instances::Sounds;
use sim_sound::owners::Owner;
use sim_state::{NodeMatrix, ObjectView, PlayersState, SimEvent};

/// The tables a frame's starts come from. A table not given (no map, a
/// build without that store) gives no starts.
pub struct Tables<'a> {
    pub players: &'a PlayersState,
    pub events: &'a [SimEvent],
    pub effects: Option<&'a EffectTable>,
    pub sounds: Option<&'a Sounds>,
}

/// What a capture could not record, by cause. Never a reason to stop: the
/// frame keeps the rest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Gaps {
    /// Effects started with no place: no object, and no world-space
    /// location in the effect locations' array (`locations::place`).
    pub unplaced_effects: u64,
    /// Objects whose node count passed [`MAX_NODES`]: their first
    /// `MAX_NODES` are kept.
    pub clipped_nodes: u64,
    /// Frames whose random stream could not be read: their effect starts
    /// carry seed 0.
    pub no_stream: u64,
}

/// One game's capture: the starts seen so far and reused buffers.
#[derive(Default)]
pub struct Capture {
    effects: BTreeSet<u32>,
    sounds: BTreeSet<u32>,
    nodes: Vec<NodeMatrix>,
    permutations: Vec<u8>,
    pub gaps: Gaps,
}

impl Capture {
    pub fn new() -> Self {
        Self::default()
    }

    /// A new game: every row of the tables is a start again.
    pub fn reset(&mut self) {
        self.effects.clear();
        self.sounds.clear();
    }

    /// Capture an owned picture at tick end on the game thread. A caller
    /// without a player store gets an empty player list. Requests may skip
    /// ticks, so the picture excludes events and leaves the film recorder's
    /// sound and effect start history untouched.
    pub fn picture<M: Mem + ?Sized>(
        &mut self,
        m: &M,
        tick: u32,
        player_state: Option<&PlayersState>,
    ) -> Result<Frame, Fault> {
        let mut objects = Vec::new();
        for view in sim_state::objects(m)? {
            let view = view?;
            objects.push(self.object(m, &view)?);
        }
        objects.sort_by_key(|o| o.id);
        inherit_visibility(&mut objects);
        let players = player_state.map(players).unwrap_or_default();
        Ok(Frame { tick, objects, players, ..Frame::default() })
    }

    /// The frame of film tick `tick`.
    pub fn frame<M: Mem + ?Sized>(&mut self, m: &M, tick: u32, tables: &Tables<'_>) -> Result<Frame, Fault> {
        let mut frame = self.picture(m, tick, Some(tables.players))?;
        frame.events = tables.events.iter().map(event).collect();
        // A stream the views cannot read (no map yet) seeds its starts with 0.
        let stream = stream(m).unwrap_or_else(|_| {
            self.gaps.no_stream += 1;
            0
        });
        frame.effects = self.effect_starts(m, &frame, tables.effects, stream)?;
        frame.sounds = self.sound_starts(&frame, tables.sounds);
        Ok(frame)
    }

    fn object<M: Mem + ?Sized>(&mut self, m: &M, view: &ObjectView<'_, M>) -> Result<Object, Fault> {
        let t = view.transform()?;
        let count = view.node_count()?;
        if count > MAX_NODES {
            self.gaps.clipped_nodes += 1;
        }
        self.nodes.clear();
        self.nodes.resize(count.min(MAX_NODES), NodeMatrix::default());
        let n = view.nodes(&mut self.nodes)?.min(self.nodes.len());
        self.permutations.clear();
        self.permutations.resize(256, 0);
        let regions = view.region_permutations(&mut self.permutations)?;
        let sphere = view.bounding_sphere()?;
        let vitality = view.vitality()?;
        let unit = match view.as_unit()? {
            Some(u) => Some(Unit {
                player: u.player()?.map_or(NONE, Datum::raw),
                actor: u.actor()?.map_or(NONE, Datum::raw),
                team: u.team()?,
                seat: u.seat()?.unwrap_or(-1),
                weapon: u.held_weapon()?.map_or(NONE, |w| w.0),
                aim: u.aim()?,
            }),
            None => None,
        };
        let anim = sim_state::anim(m, view.body())?.map(|a| Anim {
            graph: a.graph.unwrap_or(NONE),
            channels: a.channels.map(|c| Channel {
                graph: c.graph.unwrap_or(NONE),
                inherited: c.inherited,
                index: c.index,
                frame: c.frame,
            }),
        });
        let flags = view.flag_bits()?;
        let hidden = flags & guest_layout::object::header::DELETE != 0
            || view.body().body_flags(m)? & guest_layout::object::HIDDEN != 0;
        Ok(Object {
            id: view.id().0,
            kind: view.kind_byte()?,
            tag: view.definition()?.raw(),
            parent: view.parent()?.map_or(NONE, |p| p.0),
            flags,
            hidden,
            transform: Transform { position: t.position, forward: t.forward, up: t.up, scale: t.scale },
            velocity: view.velocity()?,
            anim,
            nodes: self.nodes[..n].iter().map(|n| Node(n.0)).collect(),
            vitality: Vitality { body: vitality.body, shield: vitality.shield, flags: vitality.flags },
            unit,
            permutations: self.permutations[..regions.min(256)].to_vec(),
            sphere: [sphere.center[0], sphere.center[1], sphere.center[2], sphere.radius],
        })
    }

    fn effect_starts<M: Mem + ?Sized>(
        &mut self,
        m: &M,
        frame: &Frame,
        table: Option<&EffectTable>,
        stream: u64,
    ) -> Result<Vec<EffectStart>, Fault> {
        let Some(table) = table else {
            self.effects.clear();
            return Ok(Vec::new());
        };
        let live: BTreeSet<u32> = table.iter().map(|(h, _)| h.raw()).collect();
        let mut starts = Vec::new();
        for (h, e) in table.iter() {
            if self.effects.contains(&h.raw()) {
                continue;
            }
            let object = e.object();
            // An effect on an object is placed by the object; one on no
            // object by its location in `[0x4ea938]`.
            let place = match world_place(frame, object) {
                Some(p) => Some(p),
                None => crate::locations::place(m, e)?,
            };
            if place.is_none() {
                self.gaps.unplaced_effects += 1;
            }
            starts.push(EffectStart {
                id: h.raw(),
                tag: e.definition(),
                object,
                position: place.map(|p| p.0),
                direction: place.map(|p| p.1),
                seed: stream,
            });
        }
        self.effects = live;
        Ok(starts)
    }

    fn sound_starts(&mut self, frame: &Frame, sounds: Option<&Sounds>) -> Vec<SoundStart> {
        let Some(sounds) = sounds else {
            self.sounds.clear();
            return Vec::new();
        };
        let live: BTreeSet<u32> = sounds.instances().iter().map(|(h, _)| h.raw()).collect();
        let mut starts = Vec::new();
        for (h, s) in sounds.instances().iter() {
            if self.sounds.contains(&h.raw()) {
                continue;
            }
            let object = match s.owner {
                Owner::Unit(object) => object,
                _ => NONE,
            };
            starts.push(SoundStart {
                id: h.raw(),
                tag: s.tag.0,
                seed: s.seed,
                gain: s.gain,
                pitch: s.pitch,
                start: s.start,
                source: s.source.0,
                object,
                position: world_place(frame, object).map(|p| p.0),
            });
        }
        self.sounds = live;
        starts
    }
}

/// Where `object` is in the world and which way it faces: its root node,
/// else its transform when it has no parent (a parented transform is
/// relative to the parent). `None` for no object.
fn world_place(frame: &Frame, object: u32) -> Option<([f32; 3], [f32; 3])> {
    let o = frame.object(object)?;
    if let Some(n) = o.nodes.first() {
        return Some(([n.0[10], n.0[11], n.0[12]], [n.0[1], n.0[2], n.0[3]]));
    }
    (o.parent == NONE).then_some((o.transform.position, o.transform.forward))
}

/// The shared random stream's two words (`[0x4e7408]`), word 0 high; 0
/// while the stream has no storage.
fn stream<M: Mem + ?Sized>(m: &M) -> Result<u64, Fault> {
    let at = Off::<u32>::new(0).read(m, sim_effects::random::STREAM)?;
    if at == 0 {
        return Ok(0);
    }
    let word = |o: u32| Off::<u32>::new(o).read(m, at);
    Ok(u64::from(word(0)?) << 32 | u64::from(word(4)?))
}

/// The listed players, as the track holds them.
pub fn players(state: &PlayersState) -> Vec<Player> {
    let mut out: Vec<Player> = sim_state::players(state)
        .into_iter()
        .map(|p| Player {
            id: p.id.0,
            name: p.name,
            team: p.team,
            unit: p.unit.map_or(NONE, |u| u.0),
            local_user: p.local_user.map_or(-1, |u| u as i16),
            camo: p.camo_timer,
            spawn_grace: p.spawn_grace,
        })
        .collect();
    out.sort_by_key(|p| p.id);
    out
}

/// One sim event, as the track holds it.
pub fn event(e: &SimEvent) -> Event {
    match e {
        SimEvent::ObjectDeleted { id, kind, definition } => {
            Event::Deleted { id: id.raw(), object_kind: *kind, tag: definition.raw() }
        }
        SimEvent::Damage(d) => Event::Damage {
            victim: d.victim.raw(),
            victim_kind: d.victim_kind,
            victim_player: d.victim_player.raw(),
            owner_player: d.owner_player.raw(),
            owner_object: d.owner_object.raw(),
            owner_team: d.owner_team,
            code: d.code,
            effect: d.effect.raw(),
            flags: d.flags,
            body: d.body,
            shield: d.shield,
            direction: d.direction,
            origin: d.origin,
            position: d.position,
        },
        SimEvent::Kill(k) => Event::Kill {
            attacker: k.attacker.raw(),
            victim: k.victim.raw(),
            code: k.code,
            victim_unit: k.victim_unit.raw(),
            attacker_unit: k.attacker_unit.raw(),
            position: k.position,
            attacker_position: k.attacker_position,
        },
        SimEvent::ActorKilled { unit, character, killer, weapon } => Event::ActorKilled {
            unit: unit.raw(),
            character: character.raw(),
            killer: killer.raw(),
            weapon: *weapon,
        },
    }
}

/// Resolve the same parent chain as the game's visibility walk (0xb9ce0)
/// from the captured objects. A stale parent or a cycle cannot be drawn.
/// The full salted id matters when a slot is reused between ticks.
fn inherit_visibility(objects: &mut [Object]) {
    if objects.iter().all(|object| object.parent == NONE) {
        return;
    }

    let mut resolved = vec![false; objects.len()];
    let mut chain = Vec::new();
    for start in 0..objects.len() {
        if resolved[start] || objects[start].parent == NONE {
            continue;
        }

        let mut index = start;
        let hidden = loop {
            let object = &objects[index];
            if resolved[index] || object.hidden || object.parent == NONE {
                break object.hidden;
            }
            let parent = object.parent;
            // Until this walk succeeds, a second visit means a cycle.
            resolved[index] = true;
            objects[index].hidden = true;
            chain.push(index);
            let Ok(next) = objects.binary_search_by_key(&parent, |o| o.id) else {
                break true;
            };
            index = next;
        };
        for index in chain.drain(..) {
            objects[index].hidden = hidden;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::{Object as Body, ObjectType, object::header};

    #[test]
    fn a_stowed_weapon_and_a_drawn_weapon_can_share_a_parent() {
        let mut pool = sim_objects::synth::Pool::new();
        let unit = pool.add(4, 0x8004, ObjectType::Biped, header::ACTIVE);
        let drawn = pool.add(2, 0x8002, ObjectType::Weapon, header::ACTIVE);
        let stowed = pool.add(3, 0x8003, ObjectType::Weapon, header::ACTIVE);
        pool.attach(drawn, unit);
        pool.attach(stowed, unit);
        let weapon = pool.body(3);
        weapon.set(&mut pool.ram, Body::BODY_FLAGS, guest_layout::object::HIDDEN).unwrap();
        let mut capture = Capture::new();
        let first = capture.picture(&pool.ram, 1, None).unwrap();
        assert!(!first.object(drawn.raw()).unwrap().hidden);
        assert!(first.object(stowed.raw()).unwrap().hidden);

        weapon.set(&mut pool.ram, Body::BODY_FLAGS, 0).unwrap();
        let second = capture.picture(&pool.ram, 2, None).unwrap();
        assert!(second.objects.iter().all(|object| !object.hidden));
        let parent = pool.body(4);
        parent.set(&mut pool.ram, Body::BODY_FLAGS, guest_layout::object::HIDDEN).unwrap();
        let third = capture.picture(&pool.ram, 3, None).unwrap();
        assert!(third.objects.iter().all(|object| object.hidden));
    }

    #[test]
    fn stale_and_cyclic_attachments_are_suppressed() {
        let mut objects = [Object::new(1), Object::new(2), Object::new(3)];
        objects[0].parent = 2;
        objects[1].parent = 1;
        objects[2].parent = 0x10001;
        inherit_visibility(&mut objects);
        assert!(objects.iter().all(|object| object.hidden));
    }

    #[test]
    fn pictures_own_their_pose_and_leave_film_starts_alone() {
        let mut pool = sim_objects::synth::Pool::new();
        let id = pool.add(4, 0x8004, ObjectType::Crate, header::ACTIVE);
        let body = pool.body(4);
        body.set(&mut pool.ram, Body::POSITION, [1.0, 2.0, 3.0]).unwrap();
        let mut capture = Capture::new();
        capture.effects.insert(10);
        capture.sounds.insert(20);
        let first = capture.picture(&pool.ram, 7, None).unwrap();
        body.set(&mut pool.ram, Body::POSITION, [4.0, 5.0, 6.0]).unwrap();
        let second = capture.picture(&pool.ram, 15, None).unwrap();
        assert_eq!((first.tick, second.tick), (7, 15));
        assert_eq!(first.object(id.raw()).unwrap().transform.position, [1.0, 2.0, 3.0]);
        assert_eq!(second.object(id.raw()).unwrap().transform.position, [4.0, 5.0, 6.0]);
        assert!(first.players.is_empty() && first.events.is_empty());
        assert!(first.effects.is_empty() && first.sounds.is_empty());
        assert_eq!(capture.effects, BTreeSet::from([10]));
        assert_eq!(capture.sounds, BTreeSet::from([20]));
        assert_eq!(capture.gaps, Gaps::default());
    }

    #[test]
    fn only_the_recording_carries_tick_events() {
        let pool = sim_objects::synth::Pool::new();
        let players = PlayersState::default();
        let events = [SimEvent::ObjectDeleted { id: Datum(0x8004_0004), kind: 1, definition: Datum(10) }];
        let tables = Tables { players: &players, events: &events, effects: None, sounds: None };
        let mut capture = Capture::new();
        let picture = capture.picture(&pool.ram, 12, Some(&players)).unwrap();
        let mut recording = capture.frame(&pool.ram, 12, &tables).unwrap();
        assert_eq!(recording.events, vec![event(&events[0])]);
        recording.events.clear();
        assert_eq!(picture, recording);
    }
}
