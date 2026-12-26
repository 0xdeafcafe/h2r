//! The custom game lobby's lines about a variant's added options
//! (docs/extensions/game/game-options-extension.md, "In the lobby"), drawn
//! by [`crate::lobby_options`] with its other lines.
//!
//! One or two options read as "Gravity: 50%"; more as "More Options: 4 on",
//! since the panel holds five lines. Two things a player must know come
//! first: that System Link plays without them, but for the time of day
//! ([`crate::variant_ext::Decision::Light`]), and how many of a Live
//! host's guests are on a build that lacks them (their presence says so,
//! [`live_hle::Hle::players_lacking`]).
//!
//! **A guest's lines.** The game's wire drops the block, so a Live guest's
//! lobby record has none. A Live host puts the block on its session as soon as
//! the lobby's variant has it, not only at the start
//! ([`crate::variant_ext::Transport`], which sends it again then), and a
//! guest reads it from there every [`EVERY`].
//!
//! The server is asked off the game's thread; the panel shows the last
//! answer.

use std::sync::atomic::Ordering;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use guest_layout::entry::Cx;
use guest_layout::memory::{GuestMemory, MemFault};
use hooks::{BuildError, Builder};
use live_proto::Xuid;
use live_proto::session::VariantExt;
use runtime::guest::Permissions;
use timeline::host_clock::Instant;
use variants::ext::{self, Ext};
use variants::ext_weapons;
use variants::record::{GameVariant, RECORD_SIZE};

use crate::layout_glue::ReadGm;
use crate::ui_kit::ids::{self, Family};
use crate::ui_kit::screen::{SLOT_LEN, SlotTexts};
use crate::variant_ext::{self, Heard, Part};

/// How often the server is asked while the lobby shows.
pub const EVERY: Duration = Duration::from_secs(5);
/// How long the asking thread waits for an answer.
const WAIT: Duration = Duration::from_secs(2);
/// Options shown one a line; more are counted in one.
const OWN_LINES: usize = 2;

const IDS: Family = ids::family("variant lobby");
static TEXTS: LazyLock<SlotTexts> = LazyLock::new(|| SlotTexts::new(IDS));
const _: () = assert!(IDS.len as usize > OWN_LINES);

/// The options of `e` that differ from the game's, one text each. The
/// script's are its own Quick Options lines.
pub fn options(e: &Ext) -> Vec<String> {
    let mut v = Vec::new();
    for (percent, what) in [
        (e.gravity, "Gravity"),
        (e.damage, "Damage"),
        (e.shield, "Shields"),
        (e.health, "Health"),
        (e.speed, "Speed"),
    ] {
        if percent != 100 {
            v.push(format!("{what}: {percent}%"));
        }
    }
    if e.unlimited_grenades {
        v.push("Unlimited Grenades: On".into());
    }
    if e.day_night {
        v.push("Day-Night Cycle: On".into());
    }
    if e.time_of_day != 0 {
        v.push(format!("Time of Day: {}", crate::variant_page::time_choice(e.time_of_day)));
    }
    if e.day_length != 0 {
        v.push(format!("Day Length: {} min", e.day_length));
    }
    if e.team_size != 0 {
        v.push(format!("Team Size: {}", e.team_size));
    }
    for (id, what) in [(e.primary, "Primary"), (e.secondary, "Secondary")] {
        if id != 0 {
            v.push(format!("{what}: {}", ext_weapons::name(id)));
        }
    }
    v
}

/// The panel's lines: what a player must know, then the options.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lines {
    pub warning: Option<String>,
    pub options: Vec<String>,
}

/// The lines for the block `e` on a machine with part `part`, `older` of
/// its guests on a build without the options.
pub fn lines(e: &Ext, part: Part, older: usize) -> Lines {
    let mut options = options(e);
    if options.is_empty() {
        return Lines::default();
    }
    let every = options.len();
    if part == Part::SystemLink {
        // The time of day is played there, and nothing else.
        options = e.light().map(|light| self::options(&light)).unwrap_or_default();
    }
    let left_out = every > options.len();
    let none = options.is_empty();
    if options.len() > OWN_LINES {
        options = vec![format!("More Options: {} on", options.len())];
    }
    if left_out {
        let warning = if none { "No extras on System Link" } else { "Only light on System Link" };
        return Lines { warning: Some(warning.into()), options };
    }
    let warning = (part == Part::LiveHost)
        .then_some(older)
        .filter(|&n| n > 0)
        .map(|n| match n {
            1 => "1 player on an older build".into(),
            n => format!("{n} players on older builds"),
        });
    Lines { warning, options }
}

/// What the server last said, and what it was last asked.
#[derive(Default)]
struct Known {
    /// The block and key a host last put on its session.
    sent: Option<([u8; ext::LEN], u64)>,
    /// The guests last asked about.
    guests: Vec<Xuid>,
    older: usize,
    /// The host's block, for the record of this key.
    host: Option<(u64, [u8; ext::LEN])>,
    asked: Option<Instant>,
    asking: bool,
}

impl Known {
    /// Whether to ask now; one request at a time, one every [`EVERY`].
    fn due(&mut self, now: Instant, changed: bool) -> bool {
        let old = self
            .asked
            .is_none_or(|t| now.saturating_duration_since(t) >= EVERY);
        if self.asking || !(old || changed) {
            return false;
        }
        self.asking = true;
        self.asked = Some(now);
        true
    }
}

/// What the lobby's guest memory says.
struct Seen {
    /// The record's key and the block it plays with.
    own: u64,
    block: [u8; ext::LEN],
    part: Part,
    guests: Vec<Xuid>,
}

/// Reads it for the variant record at `variant`; `None` for one that is no
/// record.
fn see(m: &dyn GuestMemory, variant: u32) -> Result<Option<Seen>, MemFault> {
    let mut raw = [0u8; RECORD_SIZE];
    m.read(variant, &mut raw)?;
    let Ok(record) = GameVariant::from_bytes(&raw) else {
        return Ok(None);
    };
    let (part, guests) = variant_ext::part_now(&ReadGm(m));
    Ok(Some(Seen {
        own: variant_ext::key(&raw),
        block: crate::variant_quick::block_of(&record),
        part,
        guests,
    }))
}

/// The lobby's lines and what they need from Live.
pub struct Extras {
    live: Option<Arc<live_hle::Hle>>,
    known: Arc<Mutex<Known>>,
}

/// Runs `ask` off the game's thread. The browser has no thread to give and
/// its requests never wait, so there it runs here.
fn aside(ask: impl FnOnce() + Send + 'static) -> bool {
    if cfg!(target_arch = "wasm32") {
        ask();
        return true;
    }
    std::thread::Builder::new()
        .name("variant-lobby".into())
        .spawn(ask)
        .is_ok()
}

fn lock(k: &Mutex<Known>) -> std::sync::MutexGuard<'_, Known> {
    k.lock().unwrap_or_else(|e| e.into_inner())
}

impl Extras {
    pub fn new(live: Option<Arc<live_hle::Hle>>) -> Self {
        Self {
            live,
            known: Arc::default(),
        }
    }

    /// Asks the server again when it is time: a host which of its guests
    /// lack the options, a guest for its host's block.
    fn ask(&self, part: Part, own: u64, block: [u8; ext::LEN], guests: Vec<Xuid>) {
        let Some(hle) = &self.live else {
            return;
        };
        let mut known = lock(&self.known);
        match part {
            Part::LiveHost => {
                if known.sent != Some((block, own)) {
                    known.sent = Some((block, own));
                    hle.set_session_variant_ext(Some(VariantExt::new(&block, own)));
                }
                if options(&Ext::in_effect(&block)).is_empty() {
                    return;
                }
                let changed = known.guests != guests;
                if !known.due(Instant::now(), changed) {
                    return;
                }
                if changed {
                    known.guests = guests.clone();
                    known.older = 0;
                }
                drop(known);
                let (hle, store) = (Arc::clone(hle), Arc::clone(&self.known));
                self.start(move || {
                    let answer =
                        hle.players_lacking(live_proto::capability::VARIANT_EXT, &guests, WAIT);
                    let mut known = lock(&store);
                    // An unanswered read keeps what the last one said.
                    if let live_hle::Lacking::Known(tags) = answer
                        && known.guests == guests
                    {
                        known.older = tags.len();
                    }
                    known.asking = false;
                });
            }
            Part::LiveGuest => {
                known.sent = None;
                let changed = known.host.is_some_and(|(k, _)| k != own);
                if !known.due(Instant::now(), changed) {
                    return;
                }
                drop(known);
                let (hle, store) = (Arc::clone(hle), Arc::clone(&self.known));
                self.start(move || {
                    let heard = variant_ext::heard(&hle.host_variant_ext(WAIT), own);
                    let mut known = lock(&store);
                    known.host = match heard {
                        Heard::Take(b) => Some((own, b)),
                        Heard::Wait | Heard::Nothing(_) => None,
                    };
                    known.asking = false;
                });
            }
            Part::Alone | Part::SystemLink => known.sent = None,
        }
    }

    fn start(&self, ask: impl FnOnce() + Send + 'static) {
        if !aside(ask) {
            lock(&self.known).asking = false;
        }
    }

    /// The lines for what the lobby holds now. Called with no guest memory
    /// held: it takes the Live state's lock.
    fn now(&self, seen: Seen) -> Lines {
        let Seen {
            own,
            mut block,
            part,
            guests,
        } = seen;
        self.ask(part, own, block, guests);
        let known = lock(&self.known);
        if part == Part::LiveGuest {
            block = match known.host {
                Some((k, b)) if k == own => b,
                _ => [0; ext::LEN],
            };
        }
        lines(&Ext::in_effect(&block), part, known.older)
    }

    /// The ids of the lines for the record at `variant`, their texts
    /// written: the warning's, and the options'. Every slot is written
    /// again each time, so a snapshot's page never shows another run's text.
    pub fn panel_ids(&self, cx: &Cx, variant: u32) -> Result<(Vec<u32>, Vec<u32>), MemFault> {
        if variant == 0 || TEXTS.base.load(Ordering::SeqCst) == 0 {
            return Ok((Vec::new(), Vec::new()));
        }
        let Some(seen) = cx.read(|m| see(m, variant))? else {
            return Ok((Vec::new(), Vec::new()));
        };
        let lines = self.now(seen);
        let warning = lines.warning.iter().map(|l| TEXTS.set(0, l)).collect();
        let options = lines
            .options
            .iter()
            .take(OWN_LINES)
            .zip(1..)
            .map(|(l, slot)| TEXTS.set(slot, l))
            .collect();
        TEXTS.rewrite_all();
        cx.write(|m| TEXTS.write(m))?;
        Ok((warning, options))
    }
}

/// Gives the texts a guest page and the locale source that serves them.
pub fn build(b: &mut Builder) -> Result<(), BuildError> {
    let len = (IDS.len * SLOT_LEN).next_multiple_of(0x1000);
    let base = b.guest_alloc(len, Permissions::RW)?;
    TEXTS.base.store(base, Ordering::SeqCst);
    b.locale().source("variant lobby", |id| TEXTS.address(id));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    fn half() -> Ext {
        Ext {
            gravity: 50,
            ..Ext::default()
        }
    }

    #[test]
    fn a_retail_variant_has_no_lines() {
        for part in [Part::Alone, Part::SystemLink, Part::LiveHost, Part::LiveGuest] {
            assert_eq!(lines(&Ext::default(), part, 3), Lines::default());
        }
        // A script alone has its own Quick Options lines.
        let script = Ext {
            script: ext::Script {
                mode: ext::Mode::Rules,
                ..Default::default()
            },
            ..Ext::default()
        };
        assert_eq!(lines(&script, Part::Alone, 0), Lines::default());
    }

    #[test]
    fn two_options_are_named_and_more_are_counted() {
        assert_eq!(lines(&half(), Part::Alone, 0).options, ["Gravity: 50%"]);
        let two = Ext {
            team_size: 2,
            ..half()
        };
        assert_eq!(
            lines(&two, Part::LiveGuest, 0).options,
            ["Gravity: 50%", "Team Size: 2"]
        );
        let all = Ext {
            gravity: 50,
            damage: 200,
            shield: 10,
            health: 400,
            speed: 150,
            unlimited_grenades: true,
            day_night: true,
            time_of_day: 24,
            day_length: 240,
            primary: 1,
            secondary: 2,
            team_size: 16,
            ..Ext::default()
        };
        assert_eq!(options(&all).len(), 12);
        assert_eq!(lines(&all, Part::Alone, 0).options, ["More Options: 12 on"]);
        let dusk = Ext {
            time_of_day: 19,
            ..Ext::default()
        };
        assert_eq!(options(&dusk), ["Time of Day: Dusk"]);
        // The panel's width, by the bound `lobby_options` tests with.
        let mut every = options(&all);
        for part in [Part::SystemLink, Part::LiveHost] {
            for older in [1, 15] {
                every.extend(lines(&all, part, older).warning);
            }
        }
        for line in every {
            assert!(line.chars().count() <= 26, "{line:?} is too wide");
        }
    }

    #[test]
    fn system_link_and_older_guests_are_said_first() {
        let link = lines(&half(), Part::SystemLink, 0);
        assert_eq!(link.warning.as_deref(), Some("No extras on System Link"));
        assert!(link.options.is_empty(), "nothing it does not play");
        let dusk = Ext { time_of_day: 19, ..Ext::default() };
        let own = Lines { warning: None, options: vec!["Time of Day: Dusk".into()] };
        assert_eq!(lines(&dusk, Part::SystemLink, 0), own);
        let warning = Some("Only light on System Link".into());
        assert_eq!(lines(&Ext { time_of_day: 19, ..half() }, Part::SystemLink, 0), Lines { warning, ..own });
        let host = |n| lines(&half(), Part::LiveHost, n).warning;
        assert_eq!(host(0), None);
        assert_eq!(host(1).as_deref(), Some("1 player on an older build"));
        assert_eq!(host(2).as_deref(), Some("2 players on older builds"));
        assert_eq!(lines(&half(), Part::LiveGuest, 2).warning, None);
    }

    #[test]
    fn the_server_is_asked_once_at_a_time_and_at_a_change() {
        let mut k = Known::default();
        let t = Instant::now();
        assert!(k.due(t, false));
        assert!(!k.due(t + EVERY, true), "one is out");
        k.asking = false;
        assert!(!k.due(t + EVERY / 2, false));
        assert!(k.due(t + EVERY / 2, true), "a guest came");
        k.asking = false;
        assert!(k.due(t + EVERY * 2, false));
    }

    #[test]
    fn the_lobbys_record_is_read_with_its_block() {
        const AT: u32 = 0x0060_0000;
        let mut raw = [0u8; RECORD_SIZE];
        raw[..].copy_from_slice(GameVariant::blank(variants::record::GameType::Slayer).bytes());
        raw[ext::AT..ext::AT + ext::LEN].copy_from_slice(&half().encode());
        let mut m = FakeGuest::new();
        m.put(AT, &raw);
        // No session to read: this machine alone.
        let seen = see(&m, AT).unwrap().expect("a record");
        assert_eq!(seen.part, Part::Alone);
        assert_eq!(Extras::new(None).now(seen).options, ["Gravity: 50%"]);
    }
}
