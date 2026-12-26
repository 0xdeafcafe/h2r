//! A member's refusal at the lobby's host (`variant_member`,
//! docs/extensions/forge/forge-map-variants-files.md, "The lobby").
//!
//! A member that cannot have the map of the session it joins never reaches
//! the host's game, so the signalling mailbox carries the reason: one
//! [`Signal::Refused`] with the map and the refusal's name. No sentence
//! travels: the host writes its own, about its own pick, so no player puts
//! words on another's screen. The gamertag comes from Live, by the account
//! that sent the signal.

use std::sync::Mutex;
use std::time::Duration;

use live_proto::{
    Xuid,
    maps::MapId,
    rtc::{Outgoing, Signal},
    session::Session,
};
use timeline::host_clock::Instant;

use super::{SIGNER, Signer, link_id, lock};
use crate::maps::Refusal;

/// How long a refusal is shown to the host.
const SHOWN: Duration = Duration::from_secs(20);
/// A join the title repeats says the same refusal again after this long.
const AGAIN: Duration = Duration::from_secs(10);
/// The most refusals kept; the oldest go.
const KEPT: usize = 16;

/// A player who could not join this console's lobby for its map.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemberRefusal {
    pub xuid: Xuid,
    pub gamertag: String,
    /// The map refused: the host shows it while that is still its map.
    pub map_id: MapId,
    /// The rules table's name of the refusal, as `variant_base_missing`.
    pub code: String,
    at: Instant,
}

/// The refusals heard, oldest first, one per player.
static HEARD: Mutex<Vec<MemberRefusal>> = Mutex::new(Vec::new());
/// The refusal said last.
static SAID: Mutex<Option<(String, MapId, &'static str, Instant)>> = Mutex::new(None);

/// The name of a refusal the host is told. A map the server does not know
/// is one the host's upload has not put there. A failed download says
/// nothing of the map, and a published mod has no row in the table.
fn code(why: &Refusal) -> Option<&'static str> {
    match why {
        Refusal::Variant(v) => Some(v.code),
        Refusal::Unpublished(_) => Some("variant_missing"),
        _ => None,
    }
}

/// Tells the host of the custom game `s` why this console does not join
/// it. A matchmade join goes to another session and says nothing.
pub(crate) fn say(s: &Session, why: &Refusal) {
    let (Some(code), Some(map_id), None) = (code(why), s.advertisement.map_id, s.advertisement.hopper_id) else {
        return;
    };
    let Some(signer) = lock(&SIGNER).clone() else { return };
    {
        let mut said = lock(&SAID);
        let same = said.as_ref().is_some_and(|(session, map, c, at)| {
            (session.as_str(), *map, *c) == (s.session_id.as_str(), map_id, code) && at.elapsed() < AGAIN
        });
        if same {
            return;
        }
        *said = Some((s.session_id.clone(), map_id, code, Instant::now()));
    }
    if let Err(e) = send(&signer, &s.session_id, map_id, code) {
        eprintln!("live: the host of session {} was not told {code}: {e}", s.session_id);
    }
}

pub(super) fn send(signer: &Signer, session: &str, map_id: MapId, code: &str) -> Result<(), String> {
    let signal = Signal::Refused { map_id, code: code.to_owned() };
    signer.send(session, &Outgoing { to: None, link: link_id(), signal })
}

/// `from` could not join the session this console hosts. Blocks on Live
/// for the gamertag of a player not heard from before.
pub(super) fn hear(signer: &Signer, from: Xuid, map_id: MapId, code: String) {
    let known = lock(&HEARD).iter().find(|r| r.xuid == from).map(|r| r.gamertag.clone());
    let gamertag = match known.map_or_else(|| signer.gamertag(from), Ok) {
        Ok(gamertag) => gamertag,
        Err(e) => {
            eprintln!("live: rtc: {from} could not join ({code}), and has no gamertag: {e}");
            return;
        }
    };
    eprintln!("live: {gamertag} could not join on map {map_id}: {code}");
    let mut heard = lock(&HEARD);
    heard.retain(|r| r.xuid != from);
    if heard.len() >= KEPT {
        heard.remove(0);
    }
    heard.push(MemberRefusal { xuid: from, gamertag, map_id, code, at: Instant::now() });
}

/// The player who last could not join this console's lobby on `map_id`,
/// for [`SHOWN`] after the refusal came.
pub fn member_refusal(map_id: &MapId) -> Option<MemberRefusal> {
    let heard = lock(&HEARD);
    heard.iter().rev().find(|r| r.map_id == *map_id && r.at.elapsed() < SHOWN).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::maps::VariantRefusal;

    #[test]
    fn a_host_is_told_of_its_map_variant_and_of_nothing_else() {
        let id = MapId([7; 32]);
        let variant = Refusal::Variant(VariantRefusal::new("variant_base_hash", "Basin was made for another version of lockout."));
        assert_eq!(code(&variant), Some("variant_base_hash"));
        assert_eq!(code(&Refusal::Unpublished(id)), Some("variant_missing"));
        assert_eq!(code(&Refusal::Download("timed out".into())), None);
        assert_eq!(code(&Refusal::NoBase { name: "Mod".into(), map: "lockout".into() }), None);
    }
}
