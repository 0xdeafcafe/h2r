//! Lookups over sessions: a session's secure key, a peer by its address, a
//! squad by its nonce and a live session by its identifier.

/// Sessions the session manager holds.
pub const SESSION_SLOTS: u32 = 3;
/// Dwords in a secure address.
pub const ADDRESS_WORDS: u32 = 9;
/// Dwords in a secure nonce.
pub const NONCE_WORDS: u32 = 2;
/// Dwords in a secure identifier.
pub const IDENTIFIER_WORDS: u32 = 2;
/// The membership version of a session without one.
const NO_MEMBERSHIP: u32 = u32::MAX;

/// Reads pairs of words until one differs or `words` have matched.
fn words_match<E>(words: u32, mut next: impl FnMut() -> Result<(u32, u32), E>) -> Result<bool, E> {
    for _ in 0..words {
        let (left, right) = next()?;
        if left != right {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The parts of a session's secure key record, in export order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SecureKeyPart {
    Identifier,
    Key,
    KeySlot,
    KeyIndex,
}

pub trait SecureKeyRecord {
    type Error;
    fn key_session_state(&mut self) -> Result<u32, Self::Error>;
    fn secure_key_held(&mut self) -> Result<u8, Self::Error>;
    fn key_part_wanted(&mut self, part: SecureKeyPart) -> bool;
    fn export_key_part(&mut self, part: SecureKeyPart) -> Result<(), Self::Error>;
}

pub fn secure_key<S: SecureKeyRecord>(session: &mut S) -> Result<bool, S::Error> {
    if session.key_session_state()? == 0 || session.secure_key_held()? == 0 {
        return Ok(false);
    }
    use SecureKeyPart::{Identifier, Key, KeyIndex, KeySlot};
    for part in [Identifier, Key, KeySlot, KeyIndex] {
        if session.key_part_wanted(part) {
            session.export_key_part(part)?;
        }
    }
    Ok(true)
}

pub trait PeerTable {
    type Error;
    fn peer_session_state(&mut self) -> Result<u32, Self::Error>;
    fn membership_version(&mut self) -> Result<u32, Self::Error>;
    fn peer_count(&mut self) -> Result<i32, Self::Error>;
    fn begin_peer_search(&mut self) -> Result<(), Self::Error>;
    fn begin_address_compare(&mut self, peer: u32) -> Result<(), Self::Error>;
    /// The next word of the peer's address and of the sought one.
    fn address_words(&mut self, peer: u32) -> Result<(u32, u32), Self::Error>;
    fn next_peer(&mut self, peer: u32);
}

/// The first peer with the sought secure address.
pub fn peer_by_address<S: PeerTable>(session: &mut S) -> Result<Option<u32>, S::Error> {
    if session.peer_session_state()? == 0 || session.membership_version()? == NO_MEMBERSHIP {
        return Ok(None);
    }
    let count = session.peer_count()?;
    if count <= 0 {
        return Ok(None);
    }
    session.begin_peer_search()?;
    for peer in 0..count as u32 {
        session.begin_address_compare(peer)?;
        if words_match(ADDRESS_WORDS, || session.address_words(peer))? {
            return Ok(Some(peer));
        }
        session.next_peer(peer);
    }
    Ok(None)
}

pub trait SquadList {
    type Error;
    fn squad_count(&mut self) -> Result<i32, Self::Error>;
    fn begin_squad_search(&mut self) -> Result<(), Self::Error>;
    fn begin_nonce_compare(&mut self, squad: u32) -> Result<(), Self::Error>;
    /// The next word of the squad's nonce and of the sought one.
    fn nonce_words(&mut self, squad: u32) -> Result<(u32, u32), Self::Error>;
    /// Keeps `squad` as the result.
    fn record_squad(&mut self, squad: u32) -> Result<(), Self::Error>;
    /// Takes up the result kept so far.
    fn reload_squad(&mut self) -> Result<(), Self::Error>;
    fn next_squad(&mut self, squad: u32);
    /// The search ended with squads left over.
    fn squad_search_stopped(&mut self);
}

/// The first squad with the sought nonce.
pub fn squad_by_nonce<S: SquadList>(squads: &mut S) -> Result<Option<u32>, S::Error> {
    let count = squads.squad_count()?;
    if count <= 0 {
        return Ok(None);
    }
    squads.begin_squad_search()?;
    let count = count as u32;
    for squad in 0..count {
        squads.begin_nonce_compare(squad)?;
        let matched = words_match(NONCE_WORDS, || squads.nonce_words(squad))?;
        if matched {
            squads.record_squad(squad)?;
        } else {
            squads.reload_squad()?;
        }
        squads.next_squad(squad);
        if matched {
            if squad + 1 < count {
                squads.squad_search_stopped();
            }
            return Ok(Some(squad));
        }
    }
    Ok(None)
}

pub trait SessionSlots {
    type Error;
    fn begin_session_search(&mut self) -> Result<(), Self::Error>;
    fn session_at(&mut self, slot: u32) -> Result<u32, Self::Error>;
    fn session_state(&mut self, slot: u32) -> Result<u32, Self::Error>;
    fn session_key_flag(&mut self, slot: u32) -> Result<u8, Self::Error>;
    fn begin_identifier_compare(&mut self, slot: u32) -> Result<(), Self::Error>;
    /// The next word of the session's identifier and of the sought one.
    fn identifier_words(&mut self, slot: u32) -> Result<(u32, u32), Self::Error>;
    fn next_session(&mut self, slot: u32);
}

/// The running, keyed session with the sought secure identifier.
pub fn session_by_identifier<S: SessionSlots>(manager: &mut S) -> Result<Option<u32>, S::Error> {
    manager.begin_session_search()?;
    for slot in 0..SESSION_SLOTS {
        if manager.session_at(slot)? != 0
            && manager.session_state(slot)? != 0
            && manager.session_key_flag(slot)? != 0
        {
            manager.begin_identifier_compare(slot)?;
            if words_match(IDENTIFIER_WORDS, || manager.identifier_words(slot))? {
                return Ok(Some(slot));
            }
        }
        manager.next_session(slot);
    }
    Ok(None)
}
