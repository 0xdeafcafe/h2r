//! The contact manager's point refresh and the listener that updates Halo's
//! component contacts. The event lives only for the three walks. Its five
//! fields are passed by value here, including the walk's current entity.

use super::{
    COMPONENTS, Fallback, Fpu, byte, callback, calls::Manager, contact_effects, datum, half, put_vec, put_word, removal::compact,
    vec, word,
};
use crate::mem::Journal;

pub const PROCESS: u32 = 0x0031_8fb0;
const LISTENER: u32 = 0x0027_8100;

#[derive(Clone, Copy, Debug)]
struct Event {
    manager: u32,
    a: u32,
    b: u32,
    collector: u32,
    entity: u32,
}

/// The manager retains its two entities across the world and entity
/// listeners. Halo callbacks may suspend at a body's wake.
#[derive(Clone, Debug)]
pub struct Refresh {
    event: Event,
    exposed: Option<u32>,
    entities: [u32; 2],
    list: u32,
    walk: usize,
    next: i32,
    contacts: Option<Contacts>,
    impulse: Option<contact_effects::Impulse>,
    wake: Option<contact_effects::Wake>,
}

#[derive(Clone, Copy, Debug)]
pub enum Action {
    Done,
    Listener { target: u32, listener: u32, event: u32 },
    Destroy { target: u32, body: u32 },
    Activate { world: u32, island: u32 },
}

/// `0x318fb0`, manager slot 3. The third argument (the collision input) is
/// unused. The listener receives the collector handle, even for zero points.
pub fn begin(j: &mut Journal, manager: u32, a: u32, b: u32, collector: u32) -> Result<Option<Refresh>, Fallback> {
    let array = word(j, collector)?;
    let mut point = word(j, array)?;
    let count = word(j, array.wrapping_add(4))?;
    if (count.wrapping_sub(1) as i32) >= 0 {
        for _ in 0..count {
            let id = u32::from(half(j, point.wrapping_add(0x20))?);
            let ids = word(j, manager.wrapping_add(0x30))?;
            let index = u32::from(byte(j, ids.wrapping_add(id))?);
            let dest = word(j, manager.wrapping_add(0x44))?.wrapping_add(index * 0x20);
            for offset in [0, 0x10] {
                let v = vec(j, point.wrapping_add(offset))?;
                put_vec(j, dest.wrapping_add(offset), v)?;
            }
            point = point.wrapping_add(0x30);
        }
    }
    let timer = manager.wrapping_add(0x0c);
    let left = word(j, timer)?.wrapping_sub(1);
    put_word(j, timer, left)?;
    if left != 0 {
        return Ok(None);
    }
    let ea = word(j, a.wrapping_add(0x20))?;
    let eb = word(j, b.wrapping_add(0x20))?;
    let interval = half(j, eb.wrapping_add(0x5c))?.min(half(j, ea.wrapping_add(0x5c))?);
    put_word(j, timer, u32::from(interval) + 1)?;

    // 0x318440 followed by 0x315e00 on A then B. Each walk compacts
    // its own list before the next count is read.
    let world = word(j, manager.wrapping_add(8))?;
    let event = Event { manager, a, b, collector, entity: 0 };
    let list = world.wrapping_add(0xb4);
    Ok(Some(Refresh {
        event,
        exposed: None,
        entities: [ea, eb],
        list,
        walk: 0,
        next: (word(j, list.wrapping_add(4))? as i32).wrapping_sub(1),
        contacts: None,
        impulse: None,
        wake: None,
    }))
}

impl Refresh {
    /// `frame` provides five words in the pair pass's stack block. Only
    /// external listeners need an address for the event.
    pub fn advance(&mut self, j: &mut Journal, fpu: Fpu, frame: u32) -> Result<Action, Fallback> {
        if let Some(at) = self.exposed.take() {
            self.event = Event {
                manager: word(j, at)?,
                a: word(j, at.wrapping_add(4))?,
                b: word(j, at.wrapping_add(8))?,
                collector: word(j, at.wrapping_add(12))?,
                entity: word(j, at.wrapping_add(16))?,
            };
        }
        loop {
            if let Some(scan) = self.wake.as_mut() {
                match scan.advance(j)? {
                    Some(contact_effects::WakeAction::Destroy { body, target }) => {
                        return Ok(Action::Destroy { body, target });
                    }
                    Some(contact_effects::WakeAction::Activate { world, island }) => {
                        self.wake = None;
                        return Ok(Action::Activate { world, island });
                    }
                    None => self.wake = None,
                }
            }
            if let Some(impulse) = self.impulse.take() {
                impulse.apply(j, fpu)?;
            }
            if let Some(contacts) = self.contacts.as_mut() {
                if let Some(impulse) = contacts.next(j, fpu, self.event)? {
                    let body = impulse.body;
                    if contact_effects::body_active(j, body)? == 0 && word(j, body.wrapping_add(0x44))? != 0 {
                        self.wake = Some(contact_effects::Wake::new(j, body)?);
                    }
                    self.impulse = Some(impulse);
                    continue;
                }
                self.contacts = None;
            }
            if self.next < 0 {
                compact(j, self.list)?;
                let Some(&entity) = self.entities.get(self.walk) else { return Ok(Action::Done) };
                self.walk += 1;
                self.event.entity = entity;
                self.list = entity.wrapping_add(0x60);
                self.next = (word(j, self.list.wrapping_add(4))? as i32).wrapping_sub(1);
                continue;
            }
            let data = word(j, self.list)?;
            let listener = word(j, data.wrapping_add((self.next as u32).wrapping_mul(4)))?;
            self.next -= 1;
            if listener == 0 {
                continue;
            }
            let target = word(j, word(j, listener)?.wrapping_add(8))?;
            if target == LISTENER {
                self.contacts = notify(j, self.event)?;
            } else {
                let Event { manager, a, b, collector, entity } = self.event;
                for (i, value) in [manager, a, b, collector, entity].into_iter().enumerate() {
                    put_word(j, frame.wrapping_add(i as u32 * 4), value)?;
                }
                self.exposed = Some(frame);
                return Ok(Action::Listener { target, listener, event: frame });
            }
        }
    }
}

/// The listener's progress through each point and the component's
/// contacts. An impulse can cause activation between any two matches.
#[derive(Clone, Copy, Debug)]
struct Contacts {
    component: u32,
    own: u32,
    other: u32,
    index: u32,
    peer: u32,
    point: u32,
    entry: u32,
    address: Option<u32>,
}

/// `0x278100`. The world walk has a null current entity, which selects B.
fn notify(j: &Journal, event: Event) -> Result<Option<Contacts>, Fallback> {
    let a = callback::entity(j, callback::root(j, event.a)?)?;
    let b = callback::entity(j, callback::root(j, event.b)?)?;
    if a == 0 || b == 0 {
        return Ok(None);
    }
    let ha = callback::property(j, a, 0x2001)?;
    let hb = callback::property(j, b, 0x2001)?;
    let ia = callback::property(j, a, 0x2002)?;
    let ib = callback::property(j, b, 0x2002)?;
    let (own, other, index, peer) = if event.entity == a { (ha, hb, ia, ib) } else { (hb, ha, ib, ia) };
    let component = datum(j, COMPONENTS, own, 0xa0)?;
    if byte(j, component.wrapping_add(4))? & 1 == 0 {
        return Ok(None);
    }

    Ok(Some(Contacts { component, own, other, index, peer, point: 0, entry: 0, address: None }))
}

impl Contacts {
    /// 0x1d0770 re-reads both array counts and bases. More than one entry
    /// can match a point. The shape test here uses A itself, unlike the
    /// root walk above.
    fn next(&mut self, j: &mut Journal, fpu: Fpu, event: Event) -> Result<Option<contact_effects::Impulse>, Fallback> {
        let component = self.component;
        loop {
            let point = if let Some(p) = self.address {
                p
            } else {
                let array = word(j, event.collector)?;
                if self.point as i32 >= word(j, array.wrapping_add(4))? as i32 {
                    return Ok(None);
                }
                let p = word(j, array)?.wrapping_add(self.point.wrapping_mul(0x30));
                self.address = Some(p);
                p
            };
            while (self.entry as i32) < word(j, component.wrapping_add(0x8c))? as i32 {
                let entry = word(j, component.wrapping_add(0x88))?.wrapping_add(self.entry.wrapping_mul(0x48));
                self.entry += 1;
                if half(j, entry)? == half(j, point.wrapping_add(0x20))?
                    && word(j, entry.wrapping_add(0x14))? == self.other
                    && byte(j, entry.wrapping_add(0x45))? as i8 as i32 as u32 == self.index
                    && byte(j, entry.wrapping_add(0x46))? as i8 as i32 as u32 == self.peer
                {
                    let first = callback::entity(j, event.a)?;
                    if first != 0 {
                        let flip = u8::from(first != event.entity);
                        word(j, if flip != 0 { event.a } else { event.b })?;
                        let impulse =
                            contact_effects::response(j, fpu, &mut Manager, entry, event.manager, 0, flip, self.own, self.index)?;
                        if impulse.is_some() {
                            return Ok(impulse);
                        }
                    }
                }
            }
            self.point += 1;
            self.entry = 0;
            self.address = None;
        }
    }
}
