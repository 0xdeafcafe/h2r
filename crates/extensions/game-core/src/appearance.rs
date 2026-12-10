//! The local player's Halo 2 appearance, kept as settings
//! (docs/extensions/game/player-appearance.md): the model, the two armour
//! colours and the emblem, each with retail's choices and names, saved in
//! `settings.toml` under `[appearance]`, and put on the player through the
//! game's own profile path.
//!
//! **Where retail keeps it.** A profile's appearance is eight bytes at
//! profile `+0x118`: the four colours (primary, secondary, emblem primary,
//! emblem secondary), the model, the emblem foreground, background and
//! flags. A local player slot (`0x54e8e0 + 0xc70 * port`) holds its
//! signed-in profile at `+0x18`, so the bytes sit at slot `+0x130`
//! (the profile load range-checks them at `0x1a0899` and zeroes a block
//! that fails). The bounds are `0x153750`'s (`live_proto::PlayerLook`).
//!
//! **How it reaches the player.** The configuration builder `0x18fd94`
//! copies slot `+0x130..+0x140` into the player configuration `+0x40`
//! (`0x18fe17`). `0x18fe9e` (EDI the port) rebuilds the configuration
//! and hands it to the session; the game's slot setters call it after a
//! change (`0x8c5e2`, `0x8c647`, the handicap screen at `0x2b4cbe`). The
//! simulation applies a player's new configuration with `0x14be90`, which
//! copies it to player `+0x44` and, when the player has a unit, calls
//! `0x14bfc0`: the emblem bytes go to the unit (`+0x24`) and the four
//! colours are worked out again (`0x15f330`, `0x7f790`) and set on the
//! unit (`0xbacc0`). So the colours and the emblem change on the living
//! player at once; the model is read only at a spawn (`0x14f040`, player
//! `+0x88`) and changes at the next one.
//!
//! **The colours.** Index `i` is element `i` of the globals' profile colour
//! block (`matg +0x160`, 12-byte RGB, read by `0x1a06a0`); a team game
//! puts the team's colour in the primary's place (`0x7f790`). The names
//! and the RGB are the disc's: the names are below with the tags they come
//! from, and the RGB is read from the loaded map ([`palette`]).
//!
//! **Settings and profile.** A set key wins: it is written into the slot
//! and published whenever the slot differs (after a sign-in loads the
//! profile, after a change). A key never set takes the signed-in profile's
//! value, and a change made on retail's own Appearance screen is taken into
//! the settings, so the settings and the slot agree ([`step`]).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use guest_layout::entry::{Cx, EntryError, EntryFuture, GuestCall, Ret};
use guest_layout::memory::{GuestMemory, MemFault};
use live_proto::PlayerLook;
use serde_json::{Value, json};
use settings::{Apply, Choice, Def, Kind, Scope, Source, Store, Tier, Value as SettingValue};

mod method;

pub use method::{METHOD, add_method, answer};

/// The feature id in the plan and `H2_FEATURES`.
pub const FEATURE: &str = "appearance";

/// The local player slots (`guest_layout::global::PLAYER_SLOTS`), one per
/// controller port.
pub const SLOTS: u32 = guest_layout::global::PLAYER_SLOTS.base;
pub const SLOT_STRIDE: u32 = 0xc70;
pub const PORTS: u32 = 4;
/// Slot `+0`: flags; bit 4 a signed-in profile.
pub const SLOT_FLAGS: u32 = 0x0;
pub const SLOT_SIGNED_IN: u32 = 0x10;
/// Slot `+4`: the slot's local user, -1 for none (`0x18fe9e` tests it).
pub const SLOT_LOCAL_USER: u32 = 0x4;
/// Slot `+0xc1c`: the profile's name, 32 UTF-16 units.
pub const SLOT_NAME: u32 = 0xc1c;
pub const NAME_UNITS: usize = 32;
/// Slot `+0x130`: the profile's appearance (profile `+0x118`).
pub const SLOT_LOOK: u32 = 0x130;
/// Player datum `+0x84`: the active configuration's appearance
/// (configuration `+0x44`, appearance `+0x40` within it).
pub const PLAYER_LOOK: u32 = 0x84;
/// `0x18fe9e`: rebuild a port's configuration and hand it to the session;
/// EDI the port.
pub const PUBLISH: u32 = 0x0018_fe9e;
/// The globals' profile colour block: count (i32), then elements.
pub const GLOBALS_COLOURS: u32 = 0x160;
pub const COLOUR_SIZE: u32 = 12;

/// `0x14be90`: apply a configuration to a player; the player's index on the
/// stack, the configuration in EAX. It copies the configuration to player
/// `+0xd4` (the requested one) and `+0x44` (the active one), checks it
/// (`0x14bc80`) and, with a unit, recolours it (`0x14bfc0`).
pub const APPLY: u32 = 0x0014_be90;
/// Player datum `+0xd4`: the requested configuration (`0x90` bytes), the
/// appearance at `+0x40` within it.
pub const PLAYER_REQUESTED: u32 = 0xd4;
pub const CONFIG_LOOK: u32 = 0x40;

/// What the feature calls: the publish, the apply, then the tick itself.
pub const GUEST_CALLS: &[u32] = &[PUBLISH, APPLY, guest_layout::points::GAME_TICK.base];

/// Where a look is written and applied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// The profile slot of a port, then published (`0x18fe9e`).
    Slot(u32),
    /// A living player with no slot behind it: its requested configuration,
    /// then applied (`0x14be90`).
    Player { index: u32, addr: u32 },
}

const fn c(value: i64, name: &'static str, label: &'static str) -> Choice {
    Choice { value, name, label }
}

/// The models the Player Model screen offers. The string list
/// `ui\screens\game_shell\settings_screen\player_profile\choose_player_model`
/// names them (`spartan`, `covenant`); a multiplayer spawn makes 0
/// representation 2 and 1 representation 3 (`0x14f040`).
pub static MODELS: [Choice; 2] = [c(0, "spartan", "Spartan"), c(1, "elite", "Covenant Elite")];

/// The 18 profile colours, in the globals' order. Names: the strings `0` to
/// `17` of `ui\screens\game_shell\settings_screen\player_profile\color_picker`
/// (and of `multiplayer_settings`), without their swatch glyph.
pub static COLOURS: [Choice; 18] = [
    c(0, "white", "White"),
    c(1, "steel", "Steel"),
    c(2, "red", "Red"),
    c(3, "orange", "Orange"),
    c(4, "gold", "Gold"),
    c(5, "olive", "Olive"),
    c(6, "green", "Green"),
    c(7, "sage", "Sage"),
    c(8, "cyan", "Cyan"),
    c(9, "teal", "Teal"),
    c(10, "cobalt", "Cobalt"),
    c(11, "blue", "Blue"),
    c(12, "violet", "Violet"),
    c(13, "purple", "Purple"),
    c(14, "pink", "Pink"),
    c(15, "crimson", "Crimson"),
    c(16, "brown", "Brown"),
    c(17, "tan", "Tan"),
];

/// The 64 emblem foregrounds. Names: `foreground0` to `foreground63` of
/// `ui\screens\game_shell\settings_screen\player_profile\multiplayer_settings`
/// (the same as `choose_emblem`'s `0` to `63`).
pub static FOREGROUNDS: [Choice; 64] = [
    c(0, "seventh_column", "Seventh Column"),
    c(1, "bullseye", "Bullseye"),
    c(2, "vortex", "Vortex"),
    c(3, "halt", "Halt"),
    c(4, "spartan", "Spartan"),
    c(5, "da_bomb", "Da Bomb"),
    c(6, "trinity", "Trinity"),
    c(7, "delta", "Delta"),
    c(8, "rampancy", "Rampancy"),
    c(9, "sergeant", "Sergeant"),
    c(10, "phoenix", "Phoenix"),
    c(11, "champion", "Champion"),
    c(12, "jolly_roger", "Jolly Roger"),
    c(13, "marathon", "Marathon"),
    c(14, "cube", "Cube"),
    c(15, "radioactive", "Radioactive"),
    c(16, "smiley", "Smiley"),
    c(17, "frowney", "Frowney"),
    c(18, "spearhead", "Spearhead"),
    c(19, "sol", "Sol"),
    c(20, "waypoint", "Waypoint"),
    c(21, "yin_yang", "Yin Yang"),
    c(22, "helmet", "Helmet"),
    c(23, "triad", "Triad"),
    c(24, "grunt_symbol", "Grunt Symbol"),
    c(25, "cleave", "Cleave"),
    c(26, "thor", "Thor"),
    c(27, "skull_king", "Skull King"),
    c(28, "triplicate", "Triplicate"),
    c(29, "subnova", "Subnova"),
    c(30, "flaming_ninja", "Flaming Ninja"),
    c(31, "double_crescent", "Double Crescent"),
    c(32, "spades", "Spades"),
    c(33, "clubs", "Clubs"),
    c(34, "diamonds", "Diamonds"),
    c(35, "hearts", "Hearts"),
    c(36, "wasp", "Wasp"),
    c(37, "mark_of_shame", "Mark of Shame"),
    c(38, "snake", "Snake"),
    c(39, "hawk", "Hawk"),
    c(40, "lips", "Lips"),
    c(41, "capsule", "Capsule"),
    c(42, "cancel", "Cancel"),
    c(43, "gas_mask", "Gas Mask"),
    c(44, "grenade", "Grenade"),
    c(45, "tsantsa", "Tsantsa"),
    c(46, "race", "Race"),
    c(47, "valkyrie", "Valkyrie"),
    c(48, "drone", "Drone"),
    c(49, "grunt", "Grunt"),
    c(50, "grunt_head", "Grunt Head"),
    c(51, "brute_head", "Brute Head"),
    c(52, "runes", "Runes"),
    c(53, "trident", "Trident"),
    c(54, "number_0", "Number 0"),
    c(55, "number_1", "Number 1"),
    c(56, "number_2", "Number 2"),
    c(57, "number_3", "Number 3"),
    c(58, "number_4", "Number 4"),
    c(59, "number_5", "Number 5"),
    c(60, "number_6", "Number 6"),
    c(61, "number_7", "Number 7"),
    c(62, "number_8", "Number 8"),
    c(63, "number_9", "Number 9"),
];

/// The 32 emblem backgrounds. Names: `background0` to `background31` of
/// `ui\screens\game_shell\settings_screen\player_profile\multiplayer_settings`.
pub static BACKGROUNDS: [Choice; 32] = [
    c(0, "solid", "Solid"),
    c(1, "vertical_split", "Vertical Split"),
    c(2, "horizontal_split_1", "Horizontal Split 1"),
    c(3, "horizontal_split_2", "Horizontal Split 2"),
    c(4, "vertical_gradient", "Vertical Gradient"),
    c(5, "horizontal_gradient", "Horizontal Gradient"),
    c(6, "triple_column", "Triple Column"),
    c(7, "triple_row", "Triple Row"),
    c(8, "quadrants_1", "Quadrants 1"),
    c(9, "quadrants_2", "Quadrants 2"),
    c(10, "diagonal_slice", "Diagonal Slice"),
    c(11, "cleft", "Cleft"),
    c(12, "x_1", "X 1"),
    c(13, "x_2", "X 2"),
    c(14, "circle", "Circle"),
    c(15, "diamond", "Diamond"),
    c(16, "cross", "Cross"),
    c(17, "square", "Square"),
    c(18, "dual_half_circle", "Dual Half-Circle"),
    c(19, "triangle", "Triangle"),
    c(20, "diagonal_quadrant", "Diagonal Quadrant"),
    c(21, "three_quarters", "Three Quarters"),
    c(22, "quarter", "Quarter"),
    c(23, "four_rows_1", "Four Rows 1"),
    c(24, "four_rows_2", "Four Rows 2"),
    c(25, "split_circle", "Split Circle"),
    c(26, "one_third", "One Third"),
    c(27, "two_thirds", "Two Thirds"),
    c(28, "upper_field", "Upper Field"),
    c(29, "top_and_bottom", "Top and Bottom"),
    c(30, "center_stripe", "Center Stripe"),
    c(31, "left_and_right", "Left and Right"),
];

const HELP_NOW: &str = "Part of your Halo 2 appearance, as a profile holds it. \
                        Your player changes at once, as the game recolours a player whose \
                        configuration changes; saved in settings.toml.";

/// One setting. Its default is retail's: the profile load zeroes a block
/// that fails its check (`0x1a08a8`), so 0 is every field's fallback.
const fn def(key: &'static str, label: &'static str, help: &'static str, choices: &'static [Choice], scope: Scope) -> Def {
    Def {
        key,
        label,
        help,
        kind: Kind::Choice(choices),
        default: SettingValue::Int(0),
        env: None,
        flag: None,
        aliases: &[],
        parse_env: None,
        apply: Apply::Live,
        scope,
        tier: Tier::User,
        menu: None,
    }
}

/// The settings, in the order retail's Appearance screen lists them (the
/// `multiplayer_settings` strings `player_model`, `change_color0_name` to
/// `change_color3_name`, `emblem_foreground`, `emblem_background`), with
/// its labels.
pub static DEFS: [Def; 7] = [
    def(
        "appearance.model",
        "Player Model",
        "Your multiplayer model, as a profile holds it. The game reads it when you \
         spawn, so it changes at your next spawn; saved in settings.toml.",
        &MODELS,
        Scope::Sim,
    ),
    def(
        "appearance.primary",
        "Primary Player Color",
        "Your primary armour colour. In team games your team's colour takes its place. \
         Your player changes at once; saved in settings.toml.",
        &COLOURS,
        Scope::View,
    ),
    def("appearance.secondary", "Secondary Player Color", HELP_NOW, &COLOURS, Scope::View),
    def("appearance.emblem_primary", "Primary Emblem Color", HELP_NOW, &COLOURS, Scope::View),
    def("appearance.emblem_secondary", "Secondary Emblem Color", HELP_NOW, &COLOURS, Scope::View),
    def("appearance.emblem_foreground", "Emblem Foreground", HELP_NOW, &FOREGROUNDS, Scope::View),
    def("appearance.emblem_background", "Emblem Background", HELP_NOW, &BACKGROUNDS, Scope::View),
];

/// One part of the appearance, in [`DEFS`] order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Model,
    Primary,
    Secondary,
    EmblemPrimary,
    EmblemSecondary,
    EmblemForeground,
    EmblemBackground,
}

/// When a change shows on the living player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Applies {
    /// At once (`0x14bfc0`).
    Now,
    /// At the next spawn (`0x14f040`).
    NextSpawn,
}

impl Applies {
    pub fn as_str(self) -> &'static str {
        match self {
            Applies::Now => "now",
            Applies::NextSpawn => "next_spawn",
        }
    }
}

pub const FIELDS: [Field; 7] = [
    Field::Model,
    Field::Primary,
    Field::Secondary,
    Field::EmblemPrimary,
    Field::EmblemSecondary,
    Field::EmblemForeground,
    Field::EmblemBackground,
];

impl Field {
    pub fn def(self) -> &'static Def {
        &DEFS[self as usize]
    }
    /// The field's name in `player.appearance` (the key after `appearance.`).
    pub fn name(self) -> &'static str {
        &self.def().key["appearance.".len()..]
    }
    pub fn by_name(name: &str) -> Option<Field> {
        FIELDS.into_iter().find(|f| f.name() == name)
    }
    /// The byte in the appearance block.
    pub fn byte(self) -> usize {
        match self {
            Field::Primary => 0,
            Field::Secondary => 1,
            Field::EmblemPrimary => 2,
            Field::EmblemSecondary => 3,
            Field::Model => 4,
            Field::EmblemForeground => 5,
            Field::EmblemBackground => 6,
        }
    }
    pub fn applies(self) -> Applies {
        match self {
            Field::Model => Applies::NextSpawn,
            _ => Applies::Now,
        }
    }
    pub fn choices(self) -> &'static [Choice] {
        match &self.def().kind {
            Kind::Choice(c) => c,
            _ => &[],
        }
    }
    /// The choice for byte `v`, when it is one of retail's.
    pub fn choice(self, v: u8) -> Option<&'static Choice> {
        self.choices().iter().find(|c| c.value == i64::from(v))
    }
}

/// The eight bytes, as the profile and the configuration hold them.
pub type Look = [u8; 8];

/// Whether the game's check (`0x153750`) passes `look`.
pub fn valid(look: Look) -> bool {
    PlayerLook::from_bytes(look).is_some()
}

/// `look` as names: `{"model": "spartan", "primary": "red", ...}`; a
/// byte that is none of retail's choices reads as its number.
pub fn look_json(look: Look) -> Value {
    let mut o = serde_json::Map::new();
    for f in FIELDS {
        let b = look[f.byte()];
        o.insert(
            f.name().to_owned(),
            f.choice(b).map_or_else(|| json!(b), |c| json!(c.name)),
        );
    }
    Value::Object(o)
}

// ---- guest memory ----

pub fn slot(port: u32) -> u32 {
    SLOTS + port * SLOT_STRIDE
}

/// The local player's slot, as the feature acts on it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slot {
    pub port: u32,
    /// The signed-in profile's name; `None` with no profile.
    pub profile: Option<String>,
    pub look: Look,
}

/// The slot of local user 0 (the first local player), if one is in use.
pub fn local_slot(m: &dyn GuestMemory) -> Result<Option<Slot>, MemFault> {
    for port in 0..PORTS {
        let at = slot(port);
        if m.i32(at + SLOT_LOCAL_USER)? != 0 {
            continue;
        }
        let profile = if m.u32(at + SLOT_FLAGS)? & SLOT_SIGNED_IN != 0 {
            let mut raw = [0u8; NAME_UNITS * 2];
            m.read(at + SLOT_NAME, &mut raw)?;
            let units: Vec<u16> = raw
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .take(NAME_UNITS - 1)
                .take_while(|u| *u != 0)
                .collect();
            Some(String::from_utf16_lossy(&units))
        } else {
            None
        };
        let mut look = [0u8; 8];
        m.read(at + SLOT_LOOK, &mut look)?;
        return Ok(Some(Slot { port, profile, look }));
    }
    Ok(None)
}

/// The active configuration's appearance of the player of local user 0,
/// with the player's id (`player.<slot>`), while there is one.
pub fn live_look(m: &dyn GuestMemory) -> Result<Option<(String, Look)>, MemFault> {
    Ok(live_player(m)?.map(|(index, _, look)| (format!("player.{index}"), look)))
}

/// The player of local user 0: its index, datum address and active look.
pub fn live_player(m: &dyn GuestMemory) -> Result<Option<(u32, u32, Look)>, MemFault> {
    let Some(players) = guest_layout::view::players::array(m)? else {
        return Ok(None);
    };
    for (h, p) in players.live(m, 16)? {
        if p.local_user(m)? != 0 || !p.listed(m)? {
            continue;
        }
        let mut look = [0u8; 8];
        m.read(p.addr + PLAYER_LOOK, &mut look)?;
        return Ok(Some((u32::from(h.index()), p.addr, look)));
    }
    Ok(None)
}

/// The loaded map's profile colours, as `[r, g, b]` bytes by index (the
/// block `0x1a06a0` reads); empty while no globals are loaded.
pub fn palette(m: &dyn GuestMemory) -> Result<Vec<[u8; 3]>, MemFault> {
    let globals = m.u32(crate::campaigns::GLOBALS_TAG)?;
    if globals == 0 {
        return Ok(Vec::new());
    }
    let count = m.i32(globals + GLOBALS_COLOURS)?.clamp(0, 64) as u32;
    let at = m.u32(globals + GLOBALS_COLOURS + 4)?;
    if at == 0 {
        return Ok(Vec::new());
    }
    let byte = |f: f32| (f.clamp(0.0, 1.0) * 255.0).round() as u8;
    (0..count)
        .map(|i| -> Result<[u8; 3], MemFault> {
            let e = at + i * COLOUR_SIZE;
            Ok([byte(m.f32(e)?), byte(m.f32(e + 4)?), byte(m.f32(e + 8)?)])
        })
        .collect()
}

// ---- settings and the slot ----

/// A setting's value, and whether the player chose it: it came from the
/// file, a flag or the environment, or was changed in this run by anything
/// but the feature taking the profile's value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wanted {
    pub value: u8,
    pub set: bool,
}

/// Every field's setting, in [`FIELDS`] order; `touched[i]`: field `i`
/// was changed in this run (the store keeps a key's source as it loaded).
pub fn wanted(store: &Store, touched: [bool; 7]) -> [Wanted; 7] {
    FIELDS.map(|f| match store.state(f.def().key) {
        Some(s) => Wanted {
            value: s.value.as_int().and_then(|i| u8::try_from(i).ok()).unwrap_or(0),
            set: s.source != Source::Default || touched[f as usize],
        },
        None => Wanted { value: 0, set: false },
    })
}

/// What [`step`] saw last: whose slot, and the look it left there.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tracker {
    seen: Option<(u32, Option<String>, Look)>,
}

/// What a tick does: settings to take from the slot, then a look to write
/// and publish.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Step {
    pub adopt: Vec<(Field, u8)>,
    pub write: Option<Look>,
}

/// One tick's decision.
///
/// - The same slot and profile as last tick, its look changed by the game
///   since (retail's Appearance screen): the changed fields are taken into
///   the settings, and nothing is written.
/// - Otherwise (the first look at a slot, another profile signed in, or
///   no change by the game): each set field is written over the slot when
///   it differs, and each field never set takes the slot's value (adopt).
///   After a sign-in that loads the profile's look, the set fields win.
///
/// A look the game's check would refuse is never written, and a value that
/// is none of retail's choices is never adopted.
pub fn step(t: &mut Tracker, slot: Option<&Slot>, wanted: &[Wanted; 7]) -> Step {
    let Some(s) = slot else {
        t.seen = None;
        return Step::default();
    };
    let mut out = Step::default();
    let changed_by_game = match &t.seen {
        Some((port, profile, last)) if *port == s.port && *profile == s.profile && *last != s.look => Some(*last),
        _ => None,
    };
    if let Some(last) = changed_by_game {
        for f in FIELDS {
            let b = s.look[f.byte()];
            if b != last[f.byte()] && f.choice(b).is_some() && wanted[f as usize].value != b {
                out.adopt.push((f, b));
            }
        }
    } else {
        let mut want = s.look;
        for f in FIELDS {
            let w = wanted[f as usize];
            let b = s.look[f.byte()];
            if w.set {
                want[f.byte()] = w.value;
            } else if w.value != b && f.choice(b).is_some() {
                out.adopt.push((f, b));
            }
        }
        out.write = (want != s.look && valid(want)).then_some(want);
    }
    t.seen = Some((s.port, s.profile.clone(), out.write.unwrap_or(s.look)));
    out
}

// ---- the feature ----

/// The feature's state between ticks.
pub struct Shared {
    pub store: Arc<Store>,
    tracker: Mutex<Tracker>,
    /// The tick re-entered from our own answer.
    reentry: AtomicBool,
    /// Fields changed in this run by a player (a menu row, `settings.set`,
    /// `player.appearance`), not by [`Shared::tick`] taking the profile's.
    touched: Arc<[AtomicBool; 7]>,
    /// [`Shared::tick`] is setting the profile's values.
    adopting: Arc<AtomicBool>,
    /// Theater playback: the film's players stand, so the hook is planned
    /// (the film's hook digest names it) but never writes.
    inert: bool,
}

impl Shared {
    pub fn new(store: Arc<Store>) -> Shared {
        let touched: Arc<[AtomicBool; 7]> = Arc::new(std::array::from_fn(|_| AtomicBool::new(false)));
        let adopting = Arc::new(AtomicBool::new(false));
        for f in FIELDS {
            let key = f.def().key;
            if store.def(key).is_none() {
                continue;
            }
            let (touched, adopting) = (Arc::clone(&touched), Arc::clone(&adopting));
            store.on_change(key, move |_| {
                if !adopting.load(Ordering::SeqCst) {
                    touched[f as usize].store(true, Ordering::SeqCst);
                }
            });
        }
        Shared {
            store,
            tracker: Mutex::new(Tracker::default()),
            reentry: AtomicBool::new(false),
            touched,
            adopting,
            inert: false,
        }
    }

    /// Every field's setting ([`wanted`]).
    pub fn wanted(&self) -> [Wanted; 7] {
        wanted(&self.store, std::array::from_fn(|i| self.touched[i].load(Ordering::SeqCst)))
    }

    /// One tick's [`step`] over guest memory `m`, with its adoptions made
    /// in the settings. Returns the port and the look to write and publish.
    pub fn tick(&self, m: &dyn GuestMemory) -> Option<(Target, Look)> {
        let slot = match local_slot(m) {
            Ok(s) => s,
            Err(e) => {
                logging::info!(target: "appearance", "the local player slot: {e:?}");
                None
            }
        };
        let wanted = self.wanted();
        let mut target = slot.as_ref().map(|s| Target::Slot(s.port));
        let st = {
            let mut t = self.tracker.lock().unwrap_or_else(|e| e.into_inner());
            match slot.as_ref() {
                Some(s) => step(&mut t, Some(s), &wanted),
                None => {
                    // The tracker forgets the slot; the player's look is
                    // judged afresh each tick.
                    step(&mut t, None, &wanted);
                    match live_player(m) {
                        Ok(Some((index, addr, look))) => {
                            target = Some(Target::Player { index, addr });
                            let s = Slot { port: index, profile: None, look };
                            step(&mut Tracker::default(), Some(&s), &wanted)
                        }
                        Ok(None) => Step::default(),
                        Err(e) => {
                            logging::info!(target: "appearance", "the local player: {e:?}");
                            Step::default()
                        }
                    }
                }
            }
        };
        self.adopting.store(true, Ordering::SeqCst);
        for (f, v) in &st.adopt {
            if let Err(e) = self.store.set(f.def().key, SettingValue::Int(i64::from(*v))) {
                logging::info!(target: "appearance", "{}: {e}", f.def().key);
            }
        }
        self.adopting.store(false, Ordering::SeqCst);
        target.zip(st.write)
    }
}

/// The feature: a `before` on the tick that keeps the slot and the
/// settings together and, when it writes, publishes the configuration.
pub struct Appearance(pub Arc<Shared>);

impl hooks::Feature for Appearance {
    fn manifest(&self) -> hooks::Manifest {
        hooks::Manifest::new(FEATURE, "The local player's appearance from the settings (model, colours, emblem)")
            .doc("docs/extensions/game/player-appearance.md")
    }

    fn build(&self, b: &mut hooks::Builder) -> Result<(), hooks::BuildError> {
        b.calls_guest_slice(GUEST_CALLS);
        let s = Arc::clone(&self.0);
        b.tick()
            .before("the profile's appearance", move |call| {
                if s.inert || s.reentry.load(Ordering::SeqCst) {
                    return Ok(hooks::TickFlow::Continue);
                }
                let write = {
                    let mem = call.ctx.memory();
                    s.tick(&*mem)
                };
                let Some((target, look)) = write else {
                    return Ok(hooks::TickFlow::Continue);
                };
                let s = Arc::clone(&s);
                call.answer_async(move |cx| -> EntryFuture { Box::pin(publish_and_tick(cx, s, target, look)) })
            })
            // Inside every other row of this class: their answers run the
            // tick we re-enter, and ours publishes inside it.
            .first()
            .after_feature(agent::sim::calls::FEATURE)
            .after_feature(agent::EDIT_LIFECYCLE)
            .after_feature(crate::skulls_custom::FEATURE)
            .after_feature(crate::map_select::FEATURE)
            .after_feature(crate::hud_kit::FEATURE)
            .after_feature("host-lobby")
            .after_feature("actor-net");
        b.snapshot(hooks::SnapshotPolicy::Stateless);
        Ok(())
    }
}

/// Writes `look` into the port's slot (its flags byte kept), publishes the
/// configuration as the game's slot setters do (`0x18fe9e`, EDI the port),
/// then runs the tick. With no slot, `look` goes into the player's
/// requested configuration and the game applies that to the player
/// (`0x14be90`, EAX the configuration, the player's index on the stack);
/// the game's own check (`0x14bc80`) still runs on it.
async fn publish_and_tick(cx: Cx, s: Arc<Shared>, target: Target, look: Look) -> Result<Ret, EntryError> {
    match target {
        Target::Slot(port) => {
            cx.write(|m| m.write(slot(port) + SLOT_LOOK, &look[..7]))?;
            cx.call(GuestCall::new(PUBLISH).edi(port)).await?;
        }
        Target::Player { index, addr } => {
            let config = addr + PLAYER_REQUESTED;
            cx.write(|m| m.write(config + CONFIG_LOOK, &look[..7]))?;
            cx.call(GuestCall::new(APPLY).eax(config).args([index])).await?;
        }
    }
    s.reentry.store(true, Ordering::SeqCst);
    let r = cx.call(GuestCall::new(guest_layout::points::GAME_TICK.base)).await;
    s.reentry.store(false, Ordering::SeqCst);
    let r = r?;
    Ok(Ret::new(r.eax, 0))
}

/// Adds the feature and `player.appearance`. Without a settings store (a
/// headless run) neither is added. Under Theater playback (`playback`) the
/// feature is planned, as the recording's was, but inert, and the method is
/// not added.
pub fn install(
    registry: &mut hooks::Registry,
    agent: Option<&agent::Agent>,
    rt: &Arc<runtime::Runtime>,
    store: Option<Arc<Store>>,
    playback: bool,
) -> anyhow::Result<bool> {
    let Some(store) = store else {
        logging::info!(target: "appearance", "off: no settings store (a headless run)");
        return Ok(false);
    };
    let mut shared = Shared::new(store);
    shared.inert = playback;
    let shared = Arc::new(shared);
    let added = registry
        .add(&Appearance(Arc::clone(&shared)))
        .map_err(|e| anyhow::anyhow!("appearance: {e}"))?;
    if !added {
        logging::info!(target: "appearance", "off: switched off (H2_FEATURES)");
    }
    if let Some(a) = agent.filter(|_| !playback) {
        add_method(a, Arc::clone(rt), Arc::clone(&shared), added);
    }
    Ok(added)
}

#[cfg(test)]
mod tests;
