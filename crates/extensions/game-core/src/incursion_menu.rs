//! Incursion uses the ordinary Party Games list and script Quick Options.
//! The lobby's Start action hands the selected record to the desktop host.
//! A countdown on the lobby's map could never start a Director.

use std::sync::{Mutex, OnceLock};

use bots::{lobby, phantom::session::at};
use guest_layout::GuestMemory;
use hooks::{Call, Flow};
use runtime::GuestFault;
use variants::record::{GameVariant, RECORD_SIZE};

use crate::lobby_tabs::{Place, RetailMode, header};
use crate::ui_kit::input::Input;
#[cfg(feature = "rules")]
use crate::variant_quick;
use crate::{lobby_start, skulls};

/// The selected variant with the same effective block Quick Options edits.
pub type Options = [u8; RECORD_SIZE];
type Launch = dyn Fn(Options) -> Result<(), String> + Send + Sync;
type Attempt = Option<(Options, Result<(), String>)>;
static LAUNCH: OnceLock<Box<Launch>> = OnceLock::new();
static PREFLIGHT: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();
static CHECK: std::sync::Once = std::sync::Once::new();
static LAST: Mutex<Attempt> = Mutex::new(None);

/// Installed only by a desktop play session that can restart into private play.
pub fn install_launch(callback: impl Fn(Options) -> Result<(), String> + Send + Sync + 'static) {
    assert!(
        LAUNCH.set(Box::new(callback)).is_ok(),
        "Incursion launcher already installed"
    );
}

/// Queue a nonblocking check of the editor only once Incursion is selected.
pub fn install_preflight(callback: impl Fn() + Send + Sync + 'static) {
    assert!(
        PREFLIGHT.set(Box::new(callback)).is_ok(),
        "Incursion preflight already installed"
    );
}

#[cfg(not(feature = "rules"))]
fn selected(_: &GameVariant) -> Option<Options> {
    None
}

#[cfg(feature = "rules")]
fn selected(v: &GameVariant) -> Option<Options> {
    static PREFIX: OnceLock<[u8; 8]> = OnceLock::new();
    let block = variant_quick::block_of(v);
    let script = variants::ext::Ext::in_effect(&block).script;
    if script.mode != variants::ext::Mode::Rules {
        return None;
    }
    let id = PREFIX.get_or_init(|| {
        let ir = ::rules::compile(::rules::builtin::INCURSION).expect("built-in Incursion script");
        ir.id().0[..8].try_into().unwrap()
    });
    if script.prefix != *id {
        return None;
    }
    let mut record = *v.bytes();
    record[variants::ext::AT..][..variants::ext::LEN].copy_from_slice(&block);
    Some(record)
}

pub(crate) fn is_incursion(v: &GameVariant) -> bool {
    selected(v).is_some()
}

// Other lobbies can retain the custom game's record while their own
// playlist, campaign or wave set controls Start. Forge still exposes
// Change Rules and needs to refuse Incursion explicitly.
pub(crate) fn custom(m: &dyn GuestMemory) -> bool {
    lobby_start::mode() != lobby_start::Mode::Firefight
        && header::retail_now(m) == Some(RetailMode::Custom)
}

const SOLO: &str = "Incursion needs player one alone in Split Screen or System Link.";
const CUSTOM: &str = "Choose Custom Games for Incursion.";
const UNAVAILABLE: &str = "Start Incursion from desktop play with Studio installed.";
const READY: &str = "Start Game relaunches Incursion on a private map. Edit Quick Options first.";
const STARTING: &str = "Launching Incursion...";

/// The private starter seats controller zero only. Do not lose other profiles,
/// discard remote peers, or turn a Live session into a private match.
fn eligible(m: &dyn GuestMemory, mode: lobby_start::Mode) -> Result<(), &'static str> {
    if mode != lobby_start::Mode::Multiplayer || header::retail_now(m) != Some(RetailMode::Custom) {
        return Err(CUSTOM);
    }
    for i in 0..skulls::LOCAL_PLAYERS {
        let flags = m
            .u32(skulls::SLOTS + i * skulls::SLOT_STRIDE)
            .map_err(|_| SOLO)?;
        if (flags & skulls::SLOT_SIGNED_IN != 0) != (i == 0) {
            return Err(SOLO);
        }
    }
    match header::place_now(m) {
        Some(Place::SplitScreen) => Ok(()),
        Some(Place::SystemLink) => {
            let facts = lobby::facts(m).map_err(|_| SOLO)?;
            let s = m.u32(lobby::SESSION).map_err(|_| SOLO)?;
            if lobby::pregame(&facts)
                && facts.leader
                && facts.countdown.is_none()
                && m.u32(s + at::PLAYER_COUNT).ok() == Some(1)
                && m.u32(s + at::PEER_COUNT).ok() == Some(1)
                && m.u32(s + at::HOST_PEER).map_err(|_| SOLO)?
                    == m.u32(s + at::LOCAL_PEER).map_err(|_| SOLO)?
            {
                Ok(())
            } else {
                Err(SOLO)
            }
        }
        _ => Err(SOLO),
    }
}

fn ready(m: &dyn GuestMemory) -> Result<(), &'static str> {
    if LAUNCH.get().is_none() {
        return Err(UNAVAILABLE);
    }
    if !bots::phantom::global().is_empty() {
        return Err("Remove Clankers before starting Incursion.");
    }
    #[cfg(feature = "rules")]
    if variant_quick::page::changes().waiting() {
        return Err("Waiting for Quick Options. Press Start again.");
    }
    eligible(m, lobby_start::mode())?;
    if let Some(check) = PREFLIGHT.get() {
        CHECK.call_once(|| check());
    }
    Ok(())
}

pub(crate) fn status(m: &dyn GuestMemory) -> Option<String> {
    let v = crate::pause_change_map::lobby_variant(m)?;
    let options = selected(&v)?;
    if !custom(m) {
        return None;
    }
    if let Err(why) = ready(m) {
        return Some(why.into());
    }
    let last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    Some(match last.as_ref() {
        Some((_, Ok(()))) => STARTING.into(),
        Some((old, Err(why))) if old == &options => why.clone(),
        _ => READY.into(),
    })
}

// A on the list goes to row zero first. A/Start on the lobby itself
// arrives as a button event. Leave unsigned controllers to the join UI.
fn pressed(m: &dyn GuestMemory, esp: u32, row: bool) -> Option<u32> {
    let item = m.u32(esp.checked_add(4)?).ok()?;
    let event = if row {
        let word = m.u32(esp.checked_add(8)?).ok()?;
        if m.u16(word).ok()? != 0 {
            return None;
        }
        m.u32(item).ok()?
    } else {
        let key = Input::from_event(m.u32(item).ok()?, m.u32(item.checked_add(8)?).ok()?)?;
        if !matches!(key, Input::A | Input::Start) {
            return None;
        }
        item
    };
    let port = m.u32(event.checked_add(4)?).ok()?;
    if port >= skulls::LOCAL_PLAYERS {
        return None;
    }
    let flags = m.u32(skulls::SLOTS + port * skulls::SLOT_STRIDE).ok()?;
    (flags & skulls::SLOT_SIGNED_IN != 0).then_some(port)
}

pub(crate) fn start(c: &mut Call, row: bool) -> Result<Flow, GuestFault> {
    let (options, allowed) = {
        let mem = c.ctx.runtime().memory();
        let Some(port) = pressed(&*mem, c.cpu.esp, row) else {
            return Ok(Flow::Continue);
        };
        let Some(record) = crate::pause_change_map::lobby_variant(&*mem) else {
            return Ok(Flow::Continue);
        };
        let Some(options) = selected(&record) else {
            return Ok(Flow::Continue);
        };
        if !custom(&*mem) {
            return Ok(Flow::Continue);
        }
        (options, port == 0 && ready(&*mem).is_ok())
    };
    if allowed && let Some(launch) = LAUNCH.get() {
        request(&LAST, options, launch.as_ref());
    }
    // Consume a refused Start too. No guest countdown, including on failure.
    c.cpu.eax = 1;
    Ok(Flow::Return(c.ret(if row { 8 } else { 4 })?))
}

fn request(last: &Mutex<Attempt>, options: Options, launch: &Launch) {
    {
        let mut attempt = last.lock().unwrap_or_else(|e| e.into_inner());
        if matches!(&*attempt, Some((_, Ok(())))) {
            return;
        }
        // Claim this press before invoking the desktop host without either lock.
        *attempt = Some((options, Ok(())));
    }
    if let Err(why) = launch(options) {
        logging::warn!(target: "incursion", "Start refused: {why}");
        *last.lock().unwrap_or_else(|e| e.into_inner()) = Some((options, Err(why)));
    }
}

#[cfg(all(test, feature = "rules"))]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;
    use lobby_start::Mode;

    fn solo() -> FakeGuest {
        let mut m = FakeGuest::new();
        m.put_u8(lobby::NETWORKING, 0)
            .put_u32(lobby::SESSION_TYPE, 1)
            .map(skulls::SLOTS, skulls::SLOT_STRIDE * skulls::LOCAL_PLAYERS)
            .put_u32(skulls::SLOTS, skulls::SLOT_SIGNED_IN);
        m
    }

    #[test]
    fn exact_script_and_quick_options_survive_the_handoff() {
        let ir = ::rules::compile(::rules::builtin::INCURSION).unwrap();
        let mut record = variants::portable::record_for(&ir, &[]).unwrap();
        let mut impostor = GameVariant::blank(variants::record::GameType::Slayer);
        impostor.set_name("Incursion").unwrap();
        assert!(selected(&impostor).is_none());
        record.set_name("My expedition").unwrap();
        let rows = variant_quick::dialog_rows_with(&record, &ir, None);
        assert_eq!(rows.len(), 6);
        for (i, pick) in [(0, 3), (1, 2), (5, 1)] {
            record = variant_quick::page::change(&record, &ir, &rows[i], pick).unwrap();
        }
        let bytes = selected(&record).unwrap();
        let v = GameVariant::from_bytes(&bytes).unwrap();
        assert_eq!(v.ext().script.options, 11);
        assert!(v.ext().day_night);
        assert_eq!(record.bytes(), &bytes);
        assert!(crate::pause_change_map::game_types::listed(v).is_none());
    }

    #[test]
    fn only_a_private_solo_host_can_leave_for_incursion() {
        let mut m = solo();
        assert_eq!(eligible(&m, Mode::Multiplayer), Ok(()));
        assert_eq!(eligible(&m, Mode::Forge), Err(CUSTOM));
        m.put_u32(skulls::SLOTS + skulls::SLOT_STRIDE, skulls::SLOT_SIGNED_IN);
        assert_eq!(eligible(&m, Mode::Multiplayer), Err(SOLO));

        let mut m = solo();
        let s = 0x300000;
        m.map(s, 0x8000)
            .put_u8(lobby::NETWORKING, 1)
            .put_u8(lobby::LOBBY_ON, 1)
            .put_u32(lobby::MAP_FAILED_HERE, 0)
            .put_u32(lobby::SESSION, s)
            .put_u32(s + at::STATE, 5)
            .put_u32(s + at::PLAYER_COUNT, 1)
            .put_u32(s + at::PEER_COUNT, 1)
            .put_u32(s + crate::variant_ext::SESSION_NETWORK_CLASS, 1)
            .put_u16(
                s + crate::coop_probe::layout::DIFFICULTY,
                crate::coop_probe::NO_DIFFICULTY,
            );
        assert_eq!(eligible(&m, Mode::Multiplayer), Ok(()));
        m.put_u32(s + at::PEER_COUNT, 2);
        assert_eq!(eligible(&m, Mode::Multiplayer), Err(SOLO));
        m.put_u32(s + at::PEER_COUNT, 1)
            .put_u32(s + at::PLAYER_COUNT, 2);
        assert_eq!(eligible(&m, Mode::Multiplayer), Err(SOLO));
        m.put_u32(s + at::PLAYER_COUNT, 1)
            .put_u32(s + crate::variant_ext::SESSION_NETWORK_CLASS, 2);
        assert_eq!(eligible(&m, Mode::Multiplayer), Err(SOLO));
    }

    #[test]
    fn row_and_controller_start_leave_setup_and_joining_alone() {
        let mut m = solo();
        let (esp, item, row, event) = (0x1100, 0x2200, 0x3300, 0x4400);
        m.put_u32(esp + 4, item)
            .put_u32(item, event)
            .put_u32(esp + 8, row)
            .put_u16(row, 0)
            .put_u32(event + 4, 0);
        assert_eq!(pressed(&m, esp, true), Some(0));
        m.put_u16(row, 1);
        assert_eq!(pressed(&m, esp, true), None);
        m.put_u32(esp + 4, event);
        for key in [Input::Start, Input::A, Input::X, Input::B] {
            let (kind, button) = key.event();
            m.put_u32(event, kind).put_u32(event + 8, button);
            assert_eq!(
                pressed(&m, esp, false),
                matches!(key, Input::Start | Input::A).then_some(0)
            );
        }
        m.put_u32(event + 4, 1)
            .put_u32(event + 8, Input::Start.event().1);
        assert_eq!(pressed(&m, esp, false), None);
    }

    #[test]
    fn refusal_can_retry_and_success_is_single_shot() {
        let last = Mutex::new(None);
        let options = [5; RECORD_SIZE];
        request(&last, options, &|_| Err("Checking editor".into()));
        assert!(matches!(&*last.lock().unwrap(), Some((_, Err(_)))));
        request(&last, options, &|bytes| {
            assert_eq!(bytes, [5; RECORD_SIZE]);
            Ok(())
        });
        request(&last, options, &|_| panic!("duplicate restart"));
    }
}
