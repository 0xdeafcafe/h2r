//! Online task queries. The task table supplies allocated slots and handles.
//! A direct kind lookup uses the fixed five-word record, while searches
//! use the table's own record stride.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TaskKind(pub u32);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Controller(pub u32);

impl Controller {
    pub const ANY_BYTE: Self = Self(255);

    fn accepts(self, actual: Self) -> bool {
        self == actual || self.0 == u32::MAX || self == Self::ANY_BYTE
    }
}

/// A direct query assumes the caller has a live handle.
pub fn task_kind<E>(
    slot: u16,
    read: impl FnOnce(u32) -> Result<TaskKind, E>,
) -> Result<TaskKind, E> {
    const WORDS_PER_TASK: u32 = 5;
    read(u32::from(slot) * WORDS_PER_TASK)
}

pub trait TaskTable {
    type Error;
    type Handle;

    fn next_index(&mut self, start: i32) -> Result<Option<i32>, Self::Error>;
    /// Select a row for the field reads below. A missing row terminates
    /// the count query before even the requested kind is needed.
    fn select(&mut self, index: i32) -> Result<bool, Self::Error>;
    fn requested_kind(&mut self) -> Result<TaskKind, Self::Error>;
    fn kind(&mut self) -> Result<TaskKind, Self::Error>;
    fn handle(&mut self, index: i32) -> Result<Self::Handle, Self::Error>;
    fn controller(&mut self) -> Result<Controller, Self::Error>;
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Query {
    Find,
    Count,
}

fn first_match<T: TaskTable, R>(
    tasks: &mut T,
    controller: Controller,
    query: Query,
    item: impl Fn(&mut T, i32) -> Result<R, T::Error>,
) -> Result<Option<R>, T::Error> {
    let mut start = 0;
    while let Some(index) = tasks.next_index(start)? {
        let present = tasks.select(index)?;
        if query == Query::Count && !present {
            break;
        }
        let requested = tasks.requested_kind()?;
        let kind = tasks.kind()?;
        // Find reads the salt even on a kind mismatch. Count never reads it.
        let result = item(tasks, index)?;
        if kind == requested && controller.accepts(tasks.controller()?) {
            return Ok(Some(result));
        }
        start = index + 1;
    }
    Ok(None)
}

pub fn find<T: TaskTable>(
    tasks: &mut T,
    controller: Controller,
) -> Result<Option<T::Handle>, T::Error> {
    first_match(tasks, controller, Query::Find, T::handle)
}

/// The count query stops at the first matching task.
pub fn count<T: TaskTable>(tasks: &mut T, controller: Controller) -> Result<u32, T::Error> {
    let matched = first_match(tasks, controller, Query::Count, |_, _| Ok(()))?;
    Ok(u32::from(matched.is_some()))
}
