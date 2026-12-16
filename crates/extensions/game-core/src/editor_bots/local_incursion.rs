//! Local Incursion has native squad authority only. It never hosts phantom peers.
use guest_layout::GuestMemory;
use std::sync::OnceLock;

/// The menu installs this once. Both the forfeit exception and the Director
/// recheck ownership against the live game each time they use it.
pub(crate) fn install_local_round_policy() -> bool {
    static INSTALLED: OnceLock<bool> = OnceLock::new();
    if super::requested().is_some() {
        return false;
    }
    *INSTALLED.get_or_init(|| {
        engine::game_shared::update::keep_round_open_when(|m| local_incursion_team(m).is_some())
    })
}

#[cfg(not(feature = "rules"))]
pub fn local_incursion_team(_: &dyn GuestMemory) -> Option<i8> {
    None
}

/// Return the human's team, never the opposing team.
#[cfg(feature = "rules")]
pub fn local_incursion_team(m: &dyn GuestMemory) -> Option<i8> {
    if super::requested().is_some() || !crate::incursion_menu::local_owned(m) {
        return None;
    }
    checked_team(m)
}

#[cfg(feature = "rules")]
fn checked_team(m: &dyn GuestMemory) -> Option<i8> {
    use crate::{level_boot as boot, skulls, variant_ext};
    use bots::{
        lobby,
        phantom::session::{self, at},
    };
    use variants::record::{GameVariant, RECORD_SIZE};

    let sim = m.u32(at::SIM_GLOBALS).ok().filter(|s| *s != 0)?;
    let globals = m.u32(boot::GAME_GLOBALS).ok().filter(|g| *g != 0)?;
    let options = globals.checked_add(boot::GLOBALS_OPTIONS)?;
    if m.u32(sim.checked_add(at::SIM_MODE)?).ok()? != session::MODE_LOCAL
        || m.u8(globals.checked_add(boot::GLOBALS_ACTIVE)?).ok()? == 0
        || m.u32(options.checked_add(boot::OPT_MODE)?).ok()? != boot::MODE_MULTIPLAYER
        || m.u8(options.checked_add(boot::OPT_SESSION)?).ok()? != 1
    {
        return None;
    }

    // Networking can stay initialized for sign-in. A local squad may
    // have no peers, or just this machine. Never accept a target session.
    if m.u8(lobby::NETWORKING).ok()? != 0 {
        if m.u32(lobby::SESSION_TYPE).ok()? > 4 {
            return None;
        }
        let squad = m.u32(lobby::SESSION).ok()?;
        if squad != 0 {
            let field = |offset| m.u32(squad.checked_add(offset)?).ok();
            let peers = field(at::PEER_COUNT)?;
            if field(variant_ext::SESSION_NETWORK_CLASS)? != 0
                || field(at::PROTOCOL)? != 0
                || field(at::PLAYER_COUNT)? > 1
                || peers > 1
                || (peers == 1 && (field(at::LOCAL_PEER)? != 0 || field(at::HOST_PEER)? != 0))
            {
                return None;
            }
        }
    }

    let mut bytes = [0; RECORD_SIZE];
    m.read(
        globals.checked_add(variant_ext::ACTIVE_VARIANT)?,
        &mut bytes,
    )
    .ok()?;
    let record = GameVariant::from_bytes(&bytes).ok()?;
    let script = record.ext().script;
    static PREFIX: OnceLock<[u8; 8]> = OnceLock::new();
    if !record.team_play()
        || script.mode != variants::ext::Mode::Rules
        || script.prefix
            != *PREFIX.get_or_init(|| {
                let ir = ::rules::compile(::rules::builtin::INCURSION)
                    .expect("built-in Incursion script");
                ir.id().0[..8].try_into().unwrap()
            })
    {
        return None;
    }

    for i in 0..skulls::LOCAL_PLAYERS {
        let flags = m.u32(skulls::SLOTS + i * skulls::SLOT_STRIDE).ok()?;
        if (flags & skulls::SLOT_SIGNED_IN != 0) != (i == 0) {
            return None;
        }
    }
    let players = guest_layout::view::players::array(m).ok()??;
    let mut live = players.live_iter(m, 16).ok()?;
    let (_, player) = live.next()?.ok()?;
    if live.next().is_some() || !player.listed(m).ok()? || player.local_user(m).ok()? != 0 {
        return None;
    }
    session::host_team(m)
        .ok()?
        .filter(|&t| t < super::TEAMS)
        .map(|t| t as i8)
}

#[cfg(all(test, feature = "rules"))]
mod tests {
    use super::*;
    use crate::{level_boot as boot, skulls, variant_ext};
    use bots::{
        lobby,
        phantom::session::{self, at},
    };
    use guest_layout::{datum::layout as datum, points, testing::FakeGuest, view::players::Player};

    const SIM: u32 = 0x10000;
    const GAME: u32 = 0x20000;
    const SQUAD: u32 = 0x30000;
    const HEADER: u32 = 0x40000;
    const PLAYER: u32 = 0x50000;
    const TEAM: u32 = PLAYER + at::PLAYER_CONFIG + at::CONFIG_TEAM as u32;

    fn solo() -> FakeGuest {
        let ir = ::rules::compile(::rules::builtin::INCURSION).unwrap();
        let record = variants::portable::record_for(&ir, &[]).unwrap();
        let mut m = FakeGuest::new();
        m.put_u32(at::SIM_GLOBALS, SIM)
            .put_u32(SIM + at::SIM_MODE, session::MODE_LOCAL)
            .put_u32(boot::GAME_GLOBALS, GAME)
            .put_u8(GAME + boot::GLOBALS_ACTIVE, 1)
            .put_u32(
                GAME + boot::GLOBALS_OPTIONS + boot::OPT_MODE,
                boot::MODE_MULTIPLAYER,
            )
            .put_u8(GAME + boot::GLOBALS_OPTIONS + boot::OPT_SESSION, 1)
            .put(GAME + variant_ext::ACTIVE_VARIANT, record.bytes())
            .put_u8(lobby::NETWORKING, 1)
            .put_u32(lobby::SESSION_TYPE, 3)
            .put_u32(lobby::SESSION, SQUAD)
            .put_u32(SQUAD + variant_ext::SESSION_NETWORK_CLASS, 0)
            .put_u32(SQUAD + at::PROTOCOL, 0)
            .put_u32(SQUAD + at::PLAYER_COUNT, 1)
            .put_u32(SQUAD + at::PEER_COUNT, 0)
            .map(skulls::SLOTS, skulls::SLOT_STRIDE * skulls::LOCAL_PLAYERS)
            .put_u32(skulls::SLOTS, skulls::SLOT_SIGNED_IN)
            .put_u32(points::PLAYERS.base, HEADER)
            .put_u32(HEADER + datum::HIGH_WATER, 1)
            .put_u32(HEADER + datum::ELEMENT_SIZE, Player::SIZE)
            .put_u32(HEADER + datum::DATA, PLAYER)
            .map(PLAYER, 2 * Player::SIZE)
            .put_u16(PLAYER, 0xe001)
            .put_u8(TEAM, 3);
        m
    }

    #[test]
    fn local_native_admission_requires_ownership_even_with_a_valid_solo_record() {
        let mut m = solo();
        assert_eq!(checked_team(&m), Some(3));
        assert_eq!(local_incursion_team(&m), None);
        m.put_u32(SQUAD + at::PEER_COUNT, 1)
            .put_u32(SQUAD + at::HOST_PEER, 0)
            .put_u32(SQUAD + at::LOCAL_PEER, 0);
        assert_eq!(checked_team(&m), Some(3));
        m.put_u32(SQUAD + at::HOST_PEER, 1);
        assert_eq!(checked_team(&m), None);
        m.put_u8(lobby::NETWORKING, 0);
        assert_eq!(checked_team(&m), Some(3));
    }

    #[test]
    fn a_changed_simulation_squad_player_or_rules_record_releases_the_round() {
        for (addr, value) in [
            (SIM + at::SIM_MODE, session::WORLD_DIST_SERVER),
            (
                GAME + boot::GLOBALS_OPTIONS + boot::OPT_MODE,
                boot::MODE_CAMPAIGN,
            ),
            (SQUAD + variant_ext::SESSION_NETWORK_CLASS, 1),
            (SQUAD + variant_ext::SESSION_NETWORK_CLASS, 2),
            (SQUAD + at::PROTOCOL, 2),
            (SQUAD + at::PEER_COUNT, 2),
            (SQUAD + at::PLAYER_COUNT, 2),
            (lobby::SESSION_TYPE, 8),
            (skulls::SLOTS + skulls::SLOT_STRIDE, skulls::SLOT_SIGNED_IN),
            (skulls::SLOTS, 0),
            (GAME + variant_ext::BLOCK, 0),
        ] {
            let mut m = solo();
            m.put_u32(addr, value);
            assert_eq!(checked_team(&m), None, "changed field {addr:#x}");
        }
        let mut m = solo();
        m.put_u8(TEAM, 0xff);
        assert_eq!(checked_team(&m), None);
        m.put_u8(TEAM, 0).put_u16(PLAYER + Player::LOCAL_USER, 1);
        assert_eq!(checked_team(&m), None);
        m.put_u16(PLAYER + Player::LOCAL_USER, 0)
            .put_u32(HEADER + datum::HIGH_WATER, 2)
            .put_u16(PLAYER + Player::SIZE, 0xe002);
        assert_eq!(checked_team(&m), None);
    }
}
