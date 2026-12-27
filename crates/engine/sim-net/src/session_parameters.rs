//! What a session's host publishes and its members read back: the remote join
//! data and the arbitration round.

/// Dwords in the remote session join data.
pub const JOIN_DATA_WORDS: u32 = 17;

/// Sees each bound a session state is compared with, in order.
pub trait StateCompares {
    fn state_compared(&mut self, state: u32, bound: u32);
}

/// Session states 3 to 8 belong to a member, joining or hosting.
fn is_member<S: StateCompares>(session: &mut S, state: u32) -> bool {
    session.state_compared(state, 2);
    if state as i32 <= 2 {
        return false;
    }
    session.state_compared(state, 8);
    state as i32 <= 8
}

/// Of the member states, 5 to 8 belong to the host.
fn is_host<S: StateCompares>(session: &mut S, state: u32) -> bool {
    for hosting in 5..=8 {
        session.state_compared(state, hosting);
        if state == hosting {
            return true;
        }
    }
    false
}

pub trait RemoteJoinData: StateCompares {
    type Error;
    fn join_state(&mut self) -> Result<u32, Self::Error>;
    fn join_data_published(&mut self) -> Result<u8, Self::Error>;
    fn copy_join_data(&mut self) -> Result<(), Self::Error>;
}

/// Whether a member had join data to copy out.
pub fn remote_join_data<S: RemoteJoinData>(session: &mut S) -> Result<bool, S::Error> {
    let state = session.join_state()?;
    if !is_member(session, state) || session.join_data_published()? == 0 {
        return Ok(false);
    }
    session.copy_join_data()?;
    Ok(true)
}

/// The round's storage. A store of an offered identifier counts the parameter
/// change between the identifier's two words.
pub trait ArbitrationRound: StateCompares {
    type Error;
    fn round_state(&mut self) -> Result<u32, Self::Error>;
    /// A member that is still joining may not set the round.
    fn refuse_joining_member(&mut self, state: u32) -> Result<(), Self::Error>;
    /// Whether the caller offered a round identifier.
    fn round_offered(&mut self) -> bool;
    fn set_round_present(&mut self, present: bool) -> Result<(), Self::Error>;
    fn copy_offered_first(&mut self) -> Result<(), Self::Error>;
    fn offered_revision(&mut self) -> Result<u32, Self::Error>;
    fn load_offered_second(&mut self) -> Result<(), Self::Error>;
    fn store_offered_revision(&mut self, old: u32, new: u32) -> Result<(), Self::Error>;
    fn store_offered_second(&mut self) -> Result<(), Self::Error>;
    fn clear_round(&mut self) -> Result<(), Self::Error>;
    fn cleared_revision(&mut self) -> Result<u32, Self::Error>;
    fn store_cleared_revision(&mut self, old: u32, new: u32) -> Result<(), Self::Error>;
}

fn next_revision(revision: u32) -> u32 {
    revision.wrapping_add(1)
}

/// Only the host sets or clears the round; returns whether it did.
pub fn set_round_id<S: ArbitrationRound>(session: &mut S) -> Result<bool, S::Error> {
    let state = session.round_state()?;
    if !is_member(session, state) {
        return Ok(false);
    }
    if !is_host(session, state) {
        session.refuse_joining_member(state)?;
        return Ok(false);
    }
    let offered = session.round_offered();
    session.set_round_present(offered)?;
    if offered {
        session.copy_offered_first()?;
        let old = session.offered_revision()?;
        session.load_offered_second()?;
        session.store_offered_revision(old, next_revision(old))?;
        session.store_offered_second()?;
    } else {
        session.clear_round()?;
        let old = session.cleared_revision()?;
        session.store_cleared_revision(old, next_revision(old))?;
    }
    Ok(true)
}
