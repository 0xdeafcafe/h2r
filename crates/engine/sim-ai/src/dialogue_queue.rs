//! Linked-list bookkeeping for the AI dialogue queues.

/// The link that names a record in the queue.
#[derive(Clone, Copy)]
pub enum Link<Record> {
    Head,
    NextOf(Record),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Removal {
    Empty,
    Missing,
    Removed,
}

/// Queue storage shared by the simulation records and the boundary adapter.
pub trait Queue {
    type Record: Copy + Eq;
    type Error;

    const END: Self::Record;

    fn head(&mut self) -> Result<Self::Record, Self::Error>;
    fn read_link(&mut self, link: Link<Self::Record>) -> Result<Self::Record, Self::Error>;
    /// Inspect the next link while walking past a record.
    fn probe_successor(&mut self, record: Self::Record) -> Result<Self::Record, Self::Error>;
    /// Read the replacement link when the current record is being removed.
    fn successor(&mut self, record: Self::Record) -> Result<Self::Record, Self::Error>;
    fn write_link(&mut self, link: Link<Self::Record>, value: Self::Record) -> Result<(), Self::Error>;
    fn count(&mut self) -> Result<u16, Self::Error>;
    fn set_count(&mut self, count: u16) -> Result<(), Self::Error>;
}

/// Unlink the first occurrence of a handle and decrement the queue's count.
pub fn remove_record<Q: Queue>(queue: &mut Q, wanted: Q::Record) -> Result<Removal, Q::Error> {
    if queue.head()? == Q::END {
        return Ok(Removal::Empty);
    }
    let mut link = Link::Head;
    loop {
        let record = queue.read_link(link)?;
        if record == wanted {
            let next = queue.successor(record)?;
            queue.write_link(link, next)?;
            let count = queue.count()?;
            queue.set_count(count.wrapping_sub(1))?;
            return Ok(Removal::Removed);
        }
        if queue.probe_successor(record)? == Q::END {
            return Ok(Removal::Missing);
        }
        link = Link::NextOf(record);
    }
}

use std::convert::Infallible;

use sim_world::Handle;

use crate::Ai;

struct StateQueue<'a> {
    ai: &'a mut Ai,
    entry: usize,
}

impl Queue for StateQueue<'_> {
    type Record = Handle;
    type Error = Infallible;
    const END: Handle = Handle::NONE;

    fn head(&mut self) -> Result<Handle, Infallible> {
        Ok(Handle::from_raw(self.ai.dialogue.head(self.entry)))
    }

    fn read_link(&mut self, link: Link<Handle>) -> Result<Handle, Infallible> {
        match link {
            Link::Head => self.head(),
            Link::NextOf(record) => self.successor(record),
        }
    }

    fn probe_successor(&mut self, record: Handle) -> Result<Handle, Infallible> {
        self.successor(record)
    }

    fn successor(&mut self, record: Handle) -> Result<Handle, Infallible> {
        let record = crate::slot!(self.ai, vocalisations, record.raw());
        Ok(Handle::from_raw(record.next()))
    }

    fn write_link(&mut self, link: Link<Handle>, value: Handle) -> Result<(), Infallible> {
        match link {
            Link::Head => self.ai.dialogue.set_head(self.entry, value.raw()),
            Link::NextOf(record) => {
                crate::slot_mut!(self.ai, vocalisations, record.raw()).set_next(value.raw());
            }
        }
        Ok(())
    }

    fn count(&mut self) -> Result<u16, Infallible> {
        Ok(self.ai.dialogue.count(self.entry))
    }

    fn set_count(&mut self, count: u16) -> Result<(), Infallible> {
        self.ai.dialogue.set_count(self.entry, count);
        Ok(())
    }
}

pub fn remove_from_state(ai: &mut Ai, entry: usize, wanted: Handle) -> bool {
    match remove_record(&mut StateQueue { ai, entry }, wanted) {
        Ok(result) => result == Removal::Removed,
        Err(never) => match never {},
    }
}
