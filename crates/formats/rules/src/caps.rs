//! The capability list and the engine API entry table, fixed per API
//! version. See `docs/formats/rules/rules-engine.md`, "The engine API" and "Roles,
//! powers and capabilities".

use crate::ty::{Ty, fixed};

/// The API version this build implements. A blob naming another is refused.
pub const API_VERSION: u16 = 1;

/// A named group of API actions a script must declare in `requires`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Capability {
    pub name: &'static str,
    /// The line the lobby and the variant screen show. A script supplies no
    /// text about its own powers.
    pub words: &'static str,
    /// Whether a script may `grant` it to a player.
    pub grantable: bool,
    /// The API version that added it.
    pub since: u16,
}

impl Entry {
    /// Whether a host can make the call in a script whose record is on the
    /// engine `carrier` (`ir::Header::engine`).
    /// A host refuses a script that calls an entry it cannot, naming the
    /// entry; nothing runs with a call stubbed out.
    pub fn hostable_on(&self, carrier: u8) -> bool {
        self.status.hostable() && self.hosts.is_none_or(|h| h.contains(&carrier))
    }
}

/// The name of the retail engine `engine` ([`CARRIERS`]), or `None` for an
/// index no script's record is on.
pub fn carrier_name(engine: u8) -> Option<&'static str> {
    CARRIERS.iter().find(|&&(_, e)| e == engine).map(|&(n, _)| n)
}

const fn cap(name: &'static str, words: &'static str, grantable: bool) -> Capability {
    Capability {
        name,
        words,
        grantable,
        since: 1,
    }
}

/// Every capability of [`API_VERSION`].
pub const CAPABILITIES: &[Capability] = &[
    cap("game.traits", "changes gravity, damage, shields and speed", false),
    cap("player.traits", "changes gravity, damage, shields and speed", false),
    cap("player.team", "moves players between teams", false),
    cap("player.spawn", "chooses where players spawn", false),
    cap("player.weapons", "gives and takes weapons", false),
    cap("player.disguise", "hides or changes a player's body", false),
    cap("player.camera", "changes the camera", false),
    cap("player.pick", "asks each player to pick from a short list before the round", false),
    cap("objects.create", "makes objects", false),
    cap("objects.delete", "removes objects", false),
    cap("objects.move", "moves objects", false),
    cap("objects.damage", "hurts players, vehicles and objects", false),
    cap("ai.squads", "places and commands AI", false),
    cap("vehicles.drive", "flies and loads vehicles", false),
    cap("bots.orders", "gives bots orders", false),
    cap("hud.message", "shows messages", false),
    cap("audio.play", "plays sounds, dialogue and music", false),
    cap("hud.widgets", "draws on the HUD", false),
    cap("hud.waypoints", "marks places and things", false),
    cap("hud.objective", "shows objectives, marks and a clock", false),
    cap(
        "hud.superbounce",
        "shows the superbounce guide: a priming HUD, marks over the map and bounce medals",
        false,
    ),
    cap("game.rounds", "plays the game in rounds", false),
    cap("sky.time", "changes the time of day", false),
    cap("firefight.director", "runs Firefight rounds, waves, lives and scores", false),
    cap("forge.move", "lets players move objects during the match", true),
    cap("forge.delete", "lets players remove objects during the match", true),
    cap("forge.place", "lets players place objects during the match", true),
    cap("forge.scale", "lets players resize objects during the match", true),
];

/// The capability named `name` in `api`, if that version has it.
pub fn capability(name: &str, api: u16) -> Option<&'static Capability> {
    CAPABILITIES
        .iter()
        .find(|c| c.name == name && c.since <= api)
}

/// Whether an entry is a read, an action, or a VM built-in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Read,
    Action,
    /// Reaches no engine entry; the VM answers it.
    VmOnly,
}

/// When an action's call is made ("Order").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    /// At once, where the handler runs.
    Now,
    /// In program order by the `before` on the next `GAME_TICK`.
    Queued,
}

/// How far the entry behind a row is known.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Status {
    /// A point or layout in `guest-layout` or `engine`.
    Named,
    /// An address in a doc, no named point yet.
    Traced,
    /// No known entry.
    Untraced,
    /// The game-side part (labels, zones, detector) is not built.
    NotBuilt,
    /// Answered by the VM.
    VmOnly,
}

impl Status {
    /// Whether a host can make the call. A host refuses a script that calls
    /// any other entry, naming it; nothing runs with a call stubbed out.
    pub fn hostable(self) -> bool {
        matches!(self, Status::Named | Status::VmOnly)
    }
}

/// One numbered API entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The number a `Call` names; equal to the entry's index in [`ENTRIES`].
    pub id: u16,
    pub name: &'static str,
    pub args: &'static [Ty],
    pub result: Option<Ty>,
    /// The capability a script must declare; `None` is `core`.
    pub cap: Option<&'static str>,
    pub kind: Kind,
    pub order: Order,
    pub status: Status,
    /// The API version that added it.
    pub since: u16,
    /// The carriers (retail engine indices, [`CARRIERS`]) a host makes the
    /// call on; `None` for every carrier. The engine routine behind such an
    /// entry is one engine's own (`reset_objective` returns an Oddball).
    pub hosts: Option<&'static [u8]>,
}

const fn read(id: u16, name: &'static str, args: &'static [Ty], result: Ty, status: Status) -> Entry {
    Entry {
        id,
        name,
        args,
        result: Some(result),
        cap: None,
        kind: Kind::Read,
        order: Order::Now,
        status,
        since: 1,
        hosts: None,
    }
}

const fn act(
    id: u16,
    name: &'static str,
    args: &'static [Ty],
    cap: Option<&'static str>,
    order: Order,
    status: Status,
) -> Entry {
    Entry {
        id,
        name,
        args,
        result: None,
        cap,
        kind: Kind::Action,
        order,
        status,
        since: 1,
        hosts: None,
    }
}

/// A message hole's value ("Messages" in
/// `docs/formats/rules/rules-language-types.md`): a VM built-in with no result
/// that queues its argument for the next `message`.
const fn fmt(id: u16, name: &'static str, args: &'static [Ty]) -> Entry {
    Entry {
        id,
        name,
        args,
        result: None,
        cap: None,
        kind: Kind::VmOnly,
        order: Order::Now,
        status: Status::VmOnly,
        since: 1,
        hosts: None,
    }
}

const fn vm(id: u16, name: &'static str, args: &'static [Ty], result: Ty) -> Entry {
    Entry {
        id,
        name,
        args,
        result: Some(result),
        cap: None,
        kind: Kind::VmOnly,
        order: Order::Now,
        status: Status::VmOnly,
        since: 1,
        hosts: None,
    }
}

use self::Order::{Now, Queued};

use self::Status::{Named, NotBuilt, Traced, Untraced};
use crate::ty::Ty::{Bool, Class, Fixed, Int, Label, Object, Player, Squad, Tag, Team, Text};

pub mod id {
    //! Entry numbers the compiler and VM name directly.
    pub const PLAYER_SCORE: u16 = 0;
    pub const TEAM_SCORE: u16 = 1;
    pub const KILLS: u16 = 2;
    pub const DEATHS: u16 = 3;
    pub const ALIVE: u16 = 4;
    pub const TEAM_OF: u16 = 5;
    pub const LIVES: u16 = 6;
    pub const ROUND_TIME_LEFT: u16 = 7;
    pub const IS_OBJECTIVE: u16 = 8;
    pub const LABEL_NUMBER: u16 = 9;
    pub const LABEL_OF: u16 = 10;
    pub const ZONE_ID: u16 = 11;
    pub const TICKS_HELD: u16 = 12;
    pub const SQUAD_ALIVE: u16 = 13;
    pub const SCORE: u16 = 14;
    pub const END_ROUND: u16 = 15;
    pub const SET_LIVES: u16 = 16;
    pub const RESPAWN: u16 = 17;
    pub const SET_GRAVITY: u16 = 18;
    pub const SET_TEAM: u16 = 19;
    pub const SET_LOADOUT: u16 = 20;
    pub const GIVE: u16 = 21;
    pub const TAKE: u16 = 22;
    pub const CREATE: u16 = 23;
    pub const DELETE: u16 = 24;
    pub const REGISTER_OBJECTIVE: u16 = 25;
    pub const PLACE_SQUAD: u16 = 26;
    pub const HUNT: u16 = 27;
    pub const ERASE_SQUAD: u16 = 28;
    pub const SPAWN_AREAS: u16 = 29;
    pub const MESSAGE: u16 = 30;
    pub const FORGE_MOVE: u16 = 31;
    pub const FORGE_DELETE: u16 = 32;
    pub const FORGE_PLACE: u16 = 33;
    pub const FORGE_SCALE: u16 = 34;
    pub const CLAMP: u16 = 35;
    pub const MIN: u16 = 36;
    pub const MAX: u16 = 37;
    pub const SQUAD: u16 = 38;
    pub const CARRIER_OF: u16 = 39;
    pub const OBJECT_TEAM: u16 = 40;
    pub const INSIDE: u16 = 41;
    pub const PLAYER_OF: u16 = 42;
    pub const SPAWN_OBJECTIVE: u16 = 43;
    pub const RESET_OBJECTIVE: u16 = 44;
    pub const ROLE_TRAITS: u16 = 45;
    pub const NOW: u16 = 46;
    pub const RANDOM: u16 = 47;
    pub const ZONE_SEEN: u16 = 48;
    pub const ZONE_DISTANCE: u16 = 49;
    pub const PLACE_SQUAD_AT: u16 = 50;
    pub const FF_ROUND: u16 = 51;
    pub const FF_WAVE: u16 = 52;
    pub const FF_SKULL: u16 = 53;
    pub const FF_LIVES: u16 = 54;
    pub const FF_SCORE: u16 = 55;
    pub const FF_RESPAWN: u16 = 56;
    pub const FF_FINISH: u16 = 57;
    pub const MESSAGE_TEAM: u16 = 58;
    pub const MESSAGE_ALL: u16 = 59;
    pub const FMT_PLAYER: u16 = 60;
    pub const FMT_TEAM: u16 = 61;
    pub const FMT_INT: u16 = 62;
    pub const FMT_TIME: u16 = 63;
    pub const FMT_ENUM: u16 = 64;
    pub const BOT_GO: u16 = 65;
    pub const BOT_HOLD: u16 = 66;
    pub const BOT_FOLLOW: u16 = 67;
    pub const BOT_ATTACK: u16 = 68;
    pub const BOT_FREE: u16 = 69;
    pub const ZONE_TEAM_DISTANCE: u16 = 70;
    pub const FF_TARGET: u16 = 71;
    pub const FF_TEAM_LIVES: u16 = 72;
    pub const FF_PLAYER_SCORE: u16 = 73;
    pub const FF_TEAM_FINISH: u16 = 74;
    pub const SPAWN_NEAR: u16 = 75;
    pub const SET_BODY: u16 = 76;
    pub const SHOW_AREA: u16 = 77;
    pub const HIDE_AREA: u16 = 78;
    pub const SAY: u16 = 79;
    pub const SOUND_AT: u16 = 80;
    pub const SOUND_TO: u16 = 81;
    pub const SOUND_TO_TEAM: u16 = 82;
    pub const SOUND_TO_ALL: u16 = 83;
    pub const MUSIC: u16 = 84;
    pub const MUSIC_STOP: u16 = 85;
    pub const ANNOUNCE: u16 = 86;
    pub const HUD_VALUE: u16 = 87;
    pub const HUD_FILL: u16 = 88;
    pub const HUD_STYLE: u16 = 89;
    pub const HUD_TEXT: u16 = 90;
    pub const HUD_SHOW: u16 = 91;
    pub const MARK: u16 = 92;
    pub const UNMARK: u16 = 93;
    pub const SIDE_OF: u16 = 94;
    pub const SLOT_OF: u16 = 95;
    pub const OBJECT_POS: u16 = 96;
    pub const OBJECT_VEL: u16 = 97;
    pub const VEC_LENGTH: u16 = 98;
    pub const TELEPORT: u16 = 99;
    pub const MOVE_TO: u16 = 100;
    pub const STOP: u16 = 101;
    pub const FLY: u16 = 102;
    pub const HOVER: u16 = 103;
    pub const SEAT: u16 = 104;
    pub const EJECT: u16 = 105;
    pub const PLACE_SQUAD_IN: u16 = 106;
    pub const UNLOAD: u16 = 107;
    pub const VEHICLE_RIDERS: u16 = 108;
    pub const VEHICLE_DRIVER: u16 = 109;
    pub const OBJECT_HEALTH: u16 = 110;
    pub const OBJECT_SHIELD: u16 = 111;
    pub const TAG_INT: u16 = 112;
    pub const TAG_FIXED: u16 = 113;
    pub const SQUAD_FIGHTING: u16 = 114;
    pub const SQUAD_STRENGTH: u16 = 115;
    pub const HUD_VALUE_FOR: u16 = 116;
    pub const AIRBORNE: u16 = 117;
    pub const CROUCHING: u16 = 118;
    pub const PRIMED: u16 = 119;
    pub const SEES: u16 = 120;
    pub const SET_OPEN: u16 = 121;
    pub const MARK_PLAYER: u16 = 122;
    pub const MARK_TEAM: u16 = 123;
    pub const OFFER_PICK: u16 = 124;
    pub const PICK_ROW: u16 = 125;
    pub const PICKED: u16 = 126;
    pub const FF_SET: u16 = 127;
    pub const ZONE_HAS_ROLE: u16 = 128;
    pub const OFFER: u16 = 129;
    pub const CHOICE: u16 = 130;
    pub const OBJECTIVE: u16 = 131;
    pub const OBJECTIVE_MARK: u16 = 132;
    pub const METER: u16 = 133;
    pub const COUNTDOWN: u16 = 134;
    pub const FF_BONUS: u16 = 135;
    pub const ZONE_PATH: u16 = 136;
    pub const SHIP_READY: u16 = 137;
    pub const FF_DROP_SQUAD: u16 = 138;
    pub const FF_SHIP_HOVER: u16 = 139;
    pub const FF_SHIP_UNLOAD: u16 = 140;
    pub const FF_SHIP_LEAVE: u16 = 141;
    pub const FF_ALLY: u16 = 142;
    pub const ZONE_FALL: u16 = 143;
    pub const PODS_FREE: u16 = 144;
    pub const POD_CLASS: u16 = 145;
    pub const POD_FLOOD: u16 = 146;
    pub const SQUAD_SHIP: u16 = 147;
    pub const NEXT_ROUND: u16 = 148;
    pub const BOT_GOAL_ATTACK: u16 = 149;
    pub const BOT_GOAL_DEFEND: u16 = 150;
    pub const BOT_GOAL_HOLD: u16 = 151;
    pub const BOT_GOAL_CLEAR: u16 = 152;
    pub const UNIT_OF: u16 = 153;
    pub const SHOW_MARKER: u16 = 154;
    pub const HIDE_MARKER: u16 = 155;
    pub const PUSH: u16 = 156;
    pub const TIME_OF_DAY: u16 = 157;
    pub const SET_TIME_OF_DAY: u16 = 158;
    pub const RESET_TIME_OF_DAY: u16 = 159;
    pub const TITLE: u16 = 160;
    pub const SET_CHECKPOINT: u16 = 161;
    pub const DAMAGE: u16 = 162;
    pub const SET_LOCKED: u16 = 163;
    pub const SET_POSITION: u16 = 164;
    pub const DROP_SQUAD: u16 = 165;
    pub const PLAY_CINEMATIC: u16 = 166;
    pub const LEVEL_SQUAD: u16 = 167;
    pub const SPAWN_SQUAD: u16 = 168;
    pub const ORDER_SQUAD: u16 = 169;
}

/// Every entry of [`API_VERSION`], indexed by number.
pub const ENTRIES: &[Entry] = &[
    // Reads.
    read(id::PLAYER_SCORE, "player_score", &[Player], Int, Named),
    read(id::TEAM_SCORE, "team_score", &[Team], Int, Named),
    read(id::KILLS, "kills", &[Player], Int, Named),
    read(id::DEATHS, "deaths", &[Player], Int, Named),
    read(id::ALIVE, "alive", &[Player], Bool, Named),
    read(id::TEAM_OF, "team_of", &[Player], Team, Named),
    read(id::LIVES, "lives", &[Player], Int, Named),
    read(id::ROUND_TIME_LEFT, "round_time_left", &[], Int, Named),
    read(id::IS_OBJECTIVE, "is_objective", &[Object], Bool, Named),
    // A labelled thing's number, label and placement id: the host's table
    // of the map's labelled things (the netgame flags in guest memory and
    // the session's Forge document; `game::rules::census`).
    read(id::LABEL_NUMBER, "label_number", &[Object], Int, Named),
    read(id::LABEL_OF, "label_of", &[Object], Label, Named),
    read(id::ZONE_ID, "zone_id", &[Object], Int, Named),
    // Answered by the VM from the zone test (`Game::zone_holder`); the
    // host's is `game::rules::world::zones`, over the labelled flags.
    vm(id::TICKS_HELD, "ticks_held", &[Object, Team], Int),
    read(id::SQUAD_ALIVE, "squad_alive", &[Squad], Int, Named),
    // Actions.
    act(id::SCORE, "score", &[Player, Int], None, Now, Named),
    // GAME_END is named; naming the winner is not traced (rules-engine.md,
    // "Round end and the winner"). `next_round` is below.
    act(id::END_ROUND, "end_round", &[Team], None, Now, Named),
    act(id::SET_LIVES, "set_lives", &[Player, Int], None, Now, Named),
    act(id::RESPAWN, "respawn", &[Player], None, Now, Named),
    act(id::SET_GRAVITY, "set_gravity", &[Fixed], Some("game.traits"), Now, Named),
    act(id::SET_TEAM, "set_team", &[Player, Team], Some("player.team"), Now, Untraced),
    // A weapon of the multiplayer weapon list (`crate::weapons`): its tag
    // through `STARTING_WEAPON_PICK` (`0x19eda0`) by its setting value, then
    // made and added to the unit as `sim.give` does (`0xb7930`, `0xb7b40`,
    // `0xcd0c0`; `game::rules::world::loadout`).
    act(id::SET_LOADOUT, "set_loadout", &[Player, Tag, Tag], Some("player.weapons"), Now, Named),
    act(id::GIVE, "give", &[Player, Tag], Some("player.weapons"), Now, Untraced),
    act(id::TAKE, "take", &[Player, Object], Some("player.weapons"), Now, Traced),
    act(id::CREATE, "create", &[Tag, Object], Some("objects.create"), Queued, Traced),
    act(id::DELETE, "delete", &[Object], Some("objects.delete"), Queued, Named),
    act(id::REGISTER_OBJECTIVE, "register_objective", &[Object, Team], None, Now, Traced),
    act(id::PLACE_SQUAD, "place_squad", &[Squad, Class, Int, Label], Some("ai.squads"), Queued, Named),
    act(id::HUNT, "hunt", &[Squad], Some("ai.squads"), Queued, Named),
    act(id::ERASE_SQUAD, "erase_squad", &[Squad], Some("ai.squads"), Queued, Named),
    // Which starting locations a team's spawns may use: those of the
    // label numbered `n`. Kept in the VM's state (`vm::Spawns`); the host
    // answers the spawn chooser's free-spot test `SPAWN_LOCATION_FREE`
    // (`0x23bb70`, called only from `PLAYER_SPAWN_LOCATION` `0x14ef00`)
    // with "blocked" for every other location, so the chooser's own
    // weighing picks among the live ones (`game::rules::world::spawns`;
    // docs/formats/rules/notes/2026-11-24-siege-spawns-and-bodies.md).
    act(id::SPAWN_AREAS, "spawn_areas", &[Team, Label, Int], Some("player.spawn"), Now, Named),
    // `message(to, text)`: the language picks this entry for a player,
    // `message_team` for a team and `message_all` for `all` ([`spelled`]).
    // The host shows it to its local users through the notification insert
    // (`hud_kit::NOTIFY`, E `0x24cbee`) and sends it to clients as a show
    // cue (docs/formats/rules/rules-world-api.md, "The show channel").
    act(id::MESSAGE, "message", &[Player, Text], Some("hud.message"), Now, Named),
    act(id::FORGE_MOVE, "forge_move", &[Object, Object], Some("forge.move"), Queued, Named),
    act(id::FORGE_DELETE, "forge_delete", &[Object], Some("forge.delete"), Queued, Named),
    act(id::FORGE_PLACE, "forge_place", &[Tag, Object], Some("forge.place"), Queued, Named),
    act(id::FORGE_SCALE, "forge_scale", &[Object, Fixed], Some("forge.scale"), Queued, Named),
    // VM built-ins.
    vm(id::CLAMP, "clamp", &[Int, Int, Int], Int),
    vm(id::MIN, "min", &[Int, Int], Int),
    vm(id::MAX, "max", &[Int, Int], Int),
    vm(id::SQUAD, "squad", &[Int], Squad),
    // The objective entries the engine ports need (rules-engine.md,
    // "Porting the seven engines").
    // An objective record's carrying player, `+0xc` (`engine::objectives`).
    read(id::CARRIER_OF, "carrier_of", &[Object], Player, Named),
    // An objective record's team (`+4`), or a netgame flag placement's team
    // through its designator (`E+0x10`, `engine::objectives::DESIGNATOR_TEAMS`);
    // neutral (8) reads as none.
    read(id::OBJECT_TEAM, "object_team", &[Object], Team, Named),
    // The player's living unit inside a zone object: the host's zone test
    // (`game::rules::world::zones`): the flag's area, else the hull of a
    // numbered label's corners, else a cylinder.
    read(id::INSIDE, "inside", &[Player, Object], Bool, Named),
    // The player whose unit an object is: the roster's units (the player
    // datum's unit), so no unit field is read.
    read(id::PLAYER_OF, "player_of", &[Object], Player, Named),
    // Create an objective at a placement and register it with a team, as
    // the CTF/Assault flag spawn `0x2422d0` (through `0x242210`) and
    // Oddball's `0x2bc1f0` do: `placement_data_new`, the place, `object_new`,
    // `OBJECTIVE_REGISTER` `0x15e050` and the object's enrolment `0xa7870`.
    act(id::SPAWN_OBJECTIVE, "spawn_objective", &[Tag, Object, Team], None, Queued, Named),
    // Return an objective to where `spawn_objective` made it, through the
    // objective return the engines share, `OBJECTIVE_RETURN` `0x15e360`
    // (CTF's `0x242b41`, Oddball's `0x2bc361`): it drops the object from
    // its carrier and moves it there
    // (docs/formats/rules/notes/2026-11-22-script-scoring-and-roles.md).
    act(id::RESET_OBJECTIVE, "reset_objective", &[Object], None, Queued, Named),
    // The VM records membership. The host answers the trait query for role holders.
    act(id::ROLE_TRAITS, "role_traits", &[Player, Bool], None, Now, Named),
    // The tick the host began (`Vm::begin_tick`).
    vm(id::NOW, "now", &[], Int),
    // The VM generator's next draw modulo `n`; 0, with no draw, for n <= 0.
    vm(id::RANDOM, "random", &[Int], Int),
    // Firefight's drop zones, as the objects labelled `ff_drop` in kit
    // order: the host's `firefight::director::ZoneSeen` per zone.
    read(id::ZONE_SEEN, "zone_seen", &[Object], Bool, Named),
    read(id::ZONE_DISTANCE, "zone_distance", &[Object], Int, Named),
    // `firefight::Command::PlaceSquad`: a kit zone index and a weapon tier.
    act(id::PLACE_SQUAD_AT, "place_squad_at", &[Squad, Class, Int, Int, Int], Some("ai.squads"), Queued, Named),
    // The Firefight director's host log entries (`firefight::Command`),
    // made at the tick boundary in program order with the squad entries.
    act(id::FF_ROUND, "ff_round", &[Int], Some("firefight.director"), Queued, Named),
    act(id::FF_WAVE, "ff_wave", &[Int], Some("firefight.director"), Queued, Named),
    act(id::FF_SKULL, "ff_skull", &[Int, Bool], Some("firefight.director"), Queued, Named),
    act(id::FF_LIVES, "ff_lives", &[Player, Int], Some("firefight.director"), Queued, Named),
    act(id::FF_SCORE, "ff_score", &[Player, Int, Bool], Some("firefight.director"), Queued, Named),
    act(id::FF_RESPAWN, "ff_respawn", &[Player], Some("firefight.director"), Queued, Named),
    act(id::FF_FINISH, "ff_finish", &[Bool], Some("firefight.director"), Queued, Named),
    // The team and everyone forms of `message(to, text)`.
    act(id::MESSAGE_TEAM, "message_team", &[Team, Text], Some("hud.message"), Now, Named),
    act(id::MESSAGE_ALL, "message_all", &[Text], Some("hud.message"), Now, Named),
    // The values of a message's holes, in hole order, directly before the
    // `message` call that shows them (the message rule, `verify.rs`). The
    // VM queues each and hands them to the message after its own
    // arguments. `fmt_time` takes ticks. `fmt_enum` takes a register of
    // any enum type (its `Enum(0)` stands for every enum, and the verifier
    // checks it apart) and hands the variant's name.
    fmt(id::FMT_PLAYER, "fmt_player", &[Player]),
    fmt(id::FMT_TEAM, "fmt_team", &[Team]),
    fmt(id::FMT_INT, "fmt_int", &[Int]),
    fmt(id::FMT_TIME, "fmt_time", &[Int]),
    fmt(id::FMT_ENUM, "fmt_enum", &[Ty::Enum(0)]),
    // Bot orders (docs/formats/rules/rules-world-api.md, "Bots"): a hint to a
    // phantom's brain on the host, delivered through the phantom registry
    // (`game::rules::world::bots`). The whole path is ours — a phantom's
    // pad is a player's input — so there is no guest point to name; named
    // means the game-side part is built here. `bot_go`'s and `bot_hold`'s
    // second argument is a labelled thing's handle (a zone fits an object);
    // the `vec` form of `at` comes with the world API's objects slice.
    act(id::BOT_GO, "bot_go", &[Player, Object], Some("bots.orders"), Queued, Named),
    act(id::BOT_HOLD, "bot_hold", &[Player, Object], Some("bots.orders"), Queued, Named),
    act(id::BOT_FOLLOW, "bot_follow", &[Player, Player], Some("bots.orders"), Queued, Named),
    act(id::BOT_ATTACK, "bot_attack", &[Player, Player], Some("bots.orders"), Queued, Named),
    act(id::BOT_FREE, "bot_free", &[Player], Some("bots.orders"), Queued, Named),
    // Firefight with two player teams (docs/formats/firefight/firefight.md, "Two
    // teams"): a drop zone's distance from one team's players
    // (`ZoneSeen::team_distance`), the team a placed squad is sent at
    // (`Command::Target`), a team's pool (`Command::TeamLives`), a player
    // kill across the teams (`ScoreReason::PlayerKill`), and the end with a
    // winning team, `none` for a draw (`Outcome::TeamWon`, `Outcome::Draw`).
    read(id::ZONE_TEAM_DISTANCE, "zone_team_distance", &[Object, Team], Int, Named),
    act(id::FF_TARGET, "ff_target", &[Squad, Team], Some("firefight.director"), Queued, Named),
    act(id::FF_TEAM_LIVES, "ff_team_lives", &[Team, Int], Some("firefight.director"), Queued, Named),
    act(id::FF_PLAYER_SCORE, "ff_player_score", &[Player, Int], Some("firefight.director"), Queued, Named),
    act(id::FF_TEAM_FINISH, "ff_team_finish", &[Team], Some("firefight.director"), Queued, Named),
    // A team's spawns use only the `n` starting locations nearest a zone
    // (`n` 0 lifts it): `spawn_areas` for a map with no labelled starting
    // locations, through the same answer of `SPAWN_LOCATION_FREE`.
    act(id::SPAWN_NEAR, "spawn_near", &[Team, Object, Int], Some("player.spawn"), Now, Named),
    // A team's players spawn in a body of the list (`crate::bodies`), or
    // their own (`none`). Kept in the VM's state (`vm::RulesExt::bodies`);
    // the host writes the body's model byte (player `+0x88`) for the
    // length of `PLAYER_SPAWN` (`0x14f2e0`), whose representation pick
    // `0x14f040` and unit handover `0x14cad0` read it
    // (`game::rules::world::body`).
    act(id::SET_BODY, "set_body", &[Team, Tag], Some("player.disguise"), Now, Named),
    // An area's wall drawn in play, in a team's colour (`none`: neutral),
    // and taken off: at most eight at once, kept in the VM's state
    // (`vm::RulesExt::shown`) so every machine and a film draw the same
    // (`game::rules::world::walls`). A display only, so no capability.
    act(id::SHOW_AREA, "show_area", &[Object, Team], None, Now, Named),
    act(id::HIDE_AREA, "hide_area", &[Object], None, Now, Named),
    // Audio (docs/formats/rules/rules-world-api.md, "Audio"). A sound is a `sound`
    // tag of the map; a `sound_to*` plays it at each audience player's own
    // unit, by the game's own sound start at the unit's head marker (the
    // path a replicated dialogue line takes), and rides the show channel as
    // a sound cue to every machine (`game::rules::world::audio`). `sound_at`
    // plays one at a point of the world, three `fixed` values, to whoever is
    // near enough to hear it. `music` and `music_stop` set the one music the
    // VM's state holds (`vm::RulesExt::music`), a looping sound of the map
    // every machine plays. `announce` names a retail game event
    // (`voice::EVENTS`), which the host posts with the player as its cause.
    // `say` has an AI unit speak a line of its own voice, named as the map's
    // dialogue banks name it and written in the call, so a host checks it at
    // the start.
    act(id::SAY, "say", &[Object, Text], Some("audio.play"), Queued, Named),
    act(id::SOUND_AT, "sound_at", &[Tag, Fixed, Fixed, Fixed], Some("audio.play"), Queued, Named),
    act(id::SOUND_TO, "sound_to", &[Tag, Player], Some("audio.play"), Queued, Named),
    act(id::SOUND_TO_TEAM, "sound_to_team", &[Tag, Team], Some("audio.play"), Queued, Named),
    act(id::SOUND_TO_ALL, "sound_to_all", &[Tag], Some("audio.play"), Queued, Named),
    act(id::MUSIC, "music", &[Tag], Some("audio.play"), Now, Named),
    act(id::MUSIC_STOP, "music_stop", &[], Some("audio.play"), Now, Named),
    act(id::ANNOUNCE, "announce", &[Text, Player], Some("audio.play"), Queued, Named),
    // The script's HUD (docs/formats/rules/rules-world-api.md, "HUD"): a widget is
    // a `hud` declaration's number (a name in the language), a waypoint a
    // `waypoint` declaration's. The VM keeps both in the show state
    // (`vm::RulesExt::show`), which every machine that runs the VM draws
    // from (`game::rules::world::hud`) and a film restores.
    act(id::HUD_VALUE, "hud_value", &[Int, Int], Some("hud.widgets"), Now, Named),
    act(id::HUD_FILL, "hud_fill", &[Int, Fixed], Some("hud.widgets"), Now, Named),
    act(id::HUD_STYLE, "hud_style", &[Int, Int], Some("hud.widgets"), Now, Named),
    act(id::HUD_TEXT, "hud_text", &[Int, Text], Some("hud.widgets"), Now, Named),
    act(id::HUD_SHOW, "hud_show", &[Int, Bool], Some("hud.widgets"), Now, Named),
    act(id::MARK, "mark", &[Int, Object], Some("hud.waypoints"), Now, Named),
    act(id::UNMARK, "unmark", &[Int], Some("hud.waypoints"), Now, Named),
    // Who a HUD widget's value names (`hud_value`): a player's side, its
    // team's index in a game with teams and 16 and its roster slot in one
    // without; and the roster slot alone. A viewer is on the side
    // (`show::Viewer::on_side`), and a widget naming a slot is worded with
    // that player's name. None (-1) for no player.
    read(id::SIDE_OF, "side_of", &[Player], Int, Named),
    read(id::SLOT_OF, "slot_of", &[Player], Int, Named),
    // Objects in motion (docs/formats/rules/rules-world-api.md, "Objects"). An
    // object's position and velocity, one axis (0 x, 1 y, 2 z) a read, in
    // world units as 16.16: `o.position` and `o.velocity` are three of
    // each (`game::rules::world::objects`). `vec_length` is the VM's own:
    // the length of three components, whole in 128 bits so no square
    // overflows (`length`, `distance` and `o.speed` are calls of it).
    read(id::OBJECT_POS, "object_pos", &[Object, Int], Fixed, Named),
    read(id::OBJECT_VEL, "object_vel", &[Object, Int], Fixed, Named),
    vm(id::VEC_LENGTH, "vec_length", &[Fixed, Fixed, Fixed], Fixed),
    // `teleport(o, at)`: the object's position set, queued to the tick
    // boundary where the engine's `OBJECT_SET_TRANSFORM` (`0xb7430`)
    // answers false for a position outside the world, which is a refused
    // call. `move_to(o, at, t)` starts a mover: a record in the VM's state
    // (`vm::RulesExt::movers`) the VM steps every tick for `t` ticks, and
    // `stop(o)` ends it with no `on arrive`.
    act(id::TELEPORT, "teleport", &[Object, Fixed, Fixed, Fixed], Some("objects.move"), Queued, Named),
    act(id::MOVE_TO, "move_to", &[Object, Fixed, Fixed, Fixed, Int], Some("objects.move"), Now, Named),
    act(id::STOP, "stop", &[Object], Some("objects.move"), Now, Named),
    // Vehicles and drop ships (docs/formats/rules/rules-world-api.md, "Vehicles and
    // drop ships"). The vehicle is an `object` a host checks at the call:
    // one that is no vehicle is a refused call. The fake models the whole group.
    //
    // `fly(v, path, t)`: the vehicle moves along the `path` label's points
    // in number order in `t` ticks, facing the tangent of its segment
    // (`crate::vehicles::Flight`). It is the world API's mover on a
    // vehicle. Havok can advance the body between notified transforms (R7).
    act(id::FLY, "fly", &[Object, Label, Int], Some("vehicles.drive"), Queued, NotBuilt),
    // `hover(v, on)`: holds the vehicle where it is. The retail body also refreshes its physics state.
    act(id::HOVER, "hover", &[Object, Bool], Some("vehicles.drive"), Queued, Named),
    // `seat(p, v)` and `eject(p)`: the player's unit enters the vehicle's
    // first free seat (the driver's first) and leaves it. The vehicle
    // entry routine `0x11ade0` behind `unit_enter_vehicle` (`0x2a3ad0`) and
    // the biped exit action still need rules host bindings.
    act(id::SEAT, "seat", &[Player, Object], Some("vehicles.drive"), Queued, Traced),
    act(id::EJECT, "eject", &[Player], Some("vehicles.drive"), Queued, Traced),
    // `place_squad_in(s, class, n, v)`: `place_squad` with the squad's
    // actors put in the vehicle's free seats, at most as many as there are
    // (loading is the vehicles capability's, not the squads').
    // AI_SQUAD_PLACE chooses a vehicle by palette and can leave actors on foot.
    act(id::PLACE_SQUAD_IN, "place_squad_in", &[Squad, Class, Int, Object], Some("vehicles.drive"), Queued, Traced),
    // `unload(v)`: everyone aboard leaves. The retail unload body accepts -1 for all seats.
    act(id::UNLOAD, "unload", &[Object], Some("vehicles.drive"), Queued, Named),
    // What is aboard (the driver and every rider, players and AI) and the
    // driver's player, or none: the unit's seat list (`UNIT_SEATS_BEGIN`
    // `0xd0620`, `UNIT_SEATS_NEXT` `0xd0690`). A non-vehicle has none.
    read(id::VEHICLE_RIDERS, "vehicle_riders", &[Object], Int, Traced),
    read(id::VEHICLE_DRIVER, "vehicle_driver", &[Object], Player, Traced),
    // Advanced data (docs/formats/rules/rules-world-api.md, "Advanced data"). A
    // unit's body and shield as a fraction of full, 0 to 1, from the unit
    // datum (`game::rules::world::data`); an object that is no unit, or is
    // gone, reads 0.
    read(id::OBJECT_HEALTH, "object_health", &[Object], Fixed, Named),
    read(id::OBJECT_SHIELD, "object_shield", &[Object], Fixed, Named),
    // A field of a tag the map holds: both arguments are written as
    // constants, and the field path is resolved at load against our typed
    // tag definitions (`fields`), so a field they lack is a load error
    // naming it. A float field is rounded once to `fixed`. The host's
    // read of a tag instance from the loaded map is not built, so a host
    // refuses a script that calls either by name.
    read(id::TAG_INT, "tag_int", &[Tag, Text], Int, Named),
    read(id::TAG_FIXED, "tag_fixed", &[Tag, Text], Fixed, Named),
    // Actor state beyond what the agent API's `world.ai` snapshot reads is
    // not traced, so a host refuses a script that reads either by name.
    read(id::SQUAD_FIGHTING, "squad_fighting", &[Squad], Bool, Untraced),
    read(id::SQUAD_STRENGTH, "squad_strength", &[Squad], Fixed, Untraced),
    // A widget's value for one player to read (`hud_value_for(w, p, n)`:
    // `n` clamped to 0..255), for a count that is each player's own, as
    // the Territories HUD's held count is. One widget at a time reads per
    // viewer; the show state keeps the table (`show::PerViewer`).
    act(id::HUD_VALUE_FOR, "hud_value_for", &[Int, Player, Int], Some("hud.widgets"), Now, Named),
    // The host answers these reads from the superbounce medal chain's
    // biped snapshot (docs/formats/rules/rules-world-api.md, "Physics").
    read(id::AIRBORNE, "airborne", &[Player], Bool, Named),
    read(id::CROUCHING, "crouching", &[Player], Bool, Named),
    read(id::PRIMED, "primed", &[Player], Bool, Named),
    // `sees(a, b)`: nothing solid between two objects. A VM read of its
    // sight table (`vm::RulesExt::sight`): a pair asked for in one tick is
    // traced by the host at the next tick boundary, and
    // answers from then on, false until its first trace.
    Entry { status: Named, ..vm(id::SEES, "sees", &[Object, Object], Bool) },
    // `set_open(o, open)`: a machine of the map (a door) worked by its own
    // position (`vm::Game::work_machine`), as its switch works it. Any other
    // object is a barrier, opened or closed by moving it. The VM keeps each
    // open barrier's closed place (`vm::RulesExt::gates`, at most
    // `vm::MAX_GATES`) and, when it opens one, steps it to the place
    // `vm::GATE_DROP` below that, which is the engine's own
    // `OBJECT_SET_TRANSFORM` put a `teleport` makes; closing steps it back.
    // A barrier already in the state asked for does nothing. The host adds
    // no call of its own for a barrier.
    act(id::SET_OPEN, "set_open", &[Object, Bool], Some("objects.move"), Now, Named),
    // `mark(wp, at, p)` and `mark(wp, at, t)`: the waypoint's audience,
    // the player's slot's bit or the bits of the team's seated players,
    // resolved in the VM from the roster every machine holds
    // (docs/formats/rules/rules-world-api.md, "HUD"). `mark(wp, at)` is every
    // viewer; `mark(wp, at, all)` is spelled the same and is `mark`.
    act(id::MARK_PLAYER, "mark_player", &[Int, Object, Player], Some("hud.waypoints"), Now, Named),
    act(id::MARK_TEAM, "mark_team", &[Int, Object, Team], Some("hud.waypoints"), Now, Named),
    // `offer_pick(n, title)`, `pick_row(n, label)`: a picker the host opens
    // for each player at the round's start, and a row of it. The VM keeps
    // the offers (`vm::RulesExt::picks`, at most `vm::MAX_PICKS` of at most
    // `vm::MAX_PICK_ROWS` rows) and each player's pick (`vm::Vm::choose`,
    // reported by the host); `picked(p, n)` reads the row, or -1. The host
    // adds no call of its own: it reads the offers after the tick.
    act(id::OFFER_PICK, "offer_pick", &[Int, Text], Some("player.pick"), Now, Named),
    act(id::PICK_ROW, "pick_row", &[Int, Text], Some("player.pick"), Now, Named),
    vm(id::PICKED, "picked", &[Player, Int], Int),
    // Firefight's sets and zone roles: `ff_set(n)` is `firefight::Command::Set`
    // (the zero-based set begins), queued with the other director entries;
    // `zone_has_role(z, mask)` reads whether the `ff_drop` zone carries any
    // role of the mask (`ZoneSeen::roles`; true for mask 0).
    act(id::FF_SET, "ff_set", &[Int], Some("firefight.director"), Queued, Named),
    read(id::ZONE_HAS_ROLE, "zone_has_role", &[Object, Int], Bool, Named),
    // `offer(p, picker, count)`: opens the first `count` rows of `picker` to
    // the player as their loadout window (`vm::Window`); `choice(p)` reads
    // the row they last picked, 0 until one is. The host asks the player
    // (`game::rules::world::choice`) and reports the pick
    // (`vm::Vm::choose_loadout`), which refuses a row the window does not
    // open. The state holds both, so a film replays them.
    act(id::OFFER, "offer", &[Player, Int, Int], Some("player.pick"), Now, Named),
    vm(id::CHOICE, "choice", &[Player], Int),
    // The scripted objective HUD (docs/tools/hud-kit/hud-kit.md, "The scripted
    // objective HUD"), per team. `objective(to, text)` is the line the HUD
    // keeps; `objective_mark(to, zone, kind)` marks a zone, kind 1 attack,
    // 2 defend, 0 lifts it (at most `vm::MAX_OBJECTIVE_MARKS`);
    // `meter(to, value, of)` is the gauge, none for `of` 0 or less;
    // `countdown(to, ticks)` is the clock, none for 0 or less. The VM
    // keeps them (`vm::RulesExt::objectives`) and the HUD reads them: the
    // host adds no call of its own. A mark is spelled `objective_mark` as
    // `mark` is the waypoint's.
    act(id::OBJECTIVE, "objective", &[Team, Text], Some("hud.objective"), Now, Named),
    act(id::OBJECTIVE_MARK, "objective_mark", &[Team, Object, Int], Some("hud.objective"), Now, Named),
    act(id::METER, "meter", &[Team, Int, Int], Some("hud.objective"), Now, Named),
    act(id::COUNTDOWN, "countdown", &[Team, Int], Some("hud.objective"), Now, Named),
    // `firefight::Command::Bonus`: the bonus round begins (`on`, for `ticks`)
    // or ends. A director rule's host log entry, queued like the rest.
    act(id::FF_BONUS, "ff_bonus", &[Bool, Int], Some("firefight.director"), Queued, Named),
    // Firefight's drop ships (docs/formats/firefight/firefight.md, "The drop ship"),
    // each by its kind (0 the Phantom, 1 the Pelican; `firefight::ShipKind`):
    // whether the kit's zone `n` has a path for the kind
    // (`firefight::director::ShipSeen`) and whether the kit's ship of the
    // kind is in the world; `ff_drop_squad` is `firefight::Command::DropSquad`
    // (a squad flown or dropped in: its arrival, then the kind of ship), and
    // the ship's hover hold, unloading and flight out are the commands of the
    // same names. `squad_ship(class)` is the kind the class's faction arrives
    // by, -1 for none (the Flood). The host makes the flights and the loads
    // (`game::firefight::ship`).
    read(id::ZONE_PATH, "zone_path", &[Int, Int], Bool, Named),
    read(id::SHIP_READY, "ship_ready", &[Int], Bool, Named),
    act(id::FF_DROP_SQUAD, "ff_drop_squad", &[Squad, Class, Int, Int, Int, Int, Int], Some("firefight.director"), Queued, Named),
    act(id::FF_SHIP_HOVER, "ff_ship_hover", &[Int, Bool], Some("firefight.director"), Queued, Named),
    act(id::FF_SHIP_UNLOAD, "ff_ship_unload", &[Int], Some("firefight.director"), Queued, Named),
    act(id::FF_SHIP_LEAVE, "ff_ship_leave", &[Int, Int], Some("firefight.director"), Queued, Named),
    // Right after the `place_squad_at` of an allied squad
    // (`Command::Ally`): the player team it serves, whose team the actors
    // join and whose `ff_hold_NN` order they are given (`game::firefight`).
    act(id::FF_ALLY, "ff_ally", &[Squad, Team], Some("firefight.director"), Queued, Named),
    // Firefight's drop pods (docs/formats/firefight/firefight.md, "Drop pods"): whether
    // kit zone `n` has a fall, how many squad pods are parked and free,
    // and whether a class's `auto` arrival is a pod
    // (`firefight::director::PodsSeen`). `ff_drop_squad`'s arrival is
    // `firefight::Arrival::number`.
    read(id::ZONE_FALL, "zone_fall", &[Int], Bool, Named),
    read(id::PODS_FREE, "pods_free", &[Class], Int, Named),
    read(id::POD_CLASS, "pod_class", &[Class], Bool, Named),
    read(id::POD_FLOOD, "pod_flood", &[Class], Bool, Named),
    read(id::SQUAD_SHIP, "squad_ship", &[Class], Int, Named),
    // The round ends and the game goes on: `ROUND_END` (`0x15b980`) asks the
    // engine's round state machine for the round's end, and the machine
    // starts the next round through its round reset, where `on round_start`
    // runs again (docs/formats/rules/notes/2026-11-27-next-round.md). The winner is
    // the script's to score; the engine is not told it.
    act(id::NEXT_ROUND, "next_round", &[Team], Some("game.rounds"), Now, Named),
    // A team's bot goals (docs/formats/rules/rules-world-api.md, "Bots"): the
    // places a script says matter to a side, which every phantom of the
    // team plays as its objective (`bots::objective::script`). The host
    // keeps the table (`game::rules::world::bots::goal`); like an order it
    // is a hint, and its zone is a labelled thing's handle.
    act(id::BOT_GOAL_ATTACK, "bot_goal_attack", &[Team, Object], Some("bots.orders"), Queued, Named),
    act(id::BOT_GOAL_DEFEND, "bot_goal_defend", &[Team, Object], Some("bots.orders"), Queued, Named),
    act(id::BOT_GOAL_HOLD, "bot_goal_hold", &[Team, Object], Some("bots.orders"), Queued, Named),
    act(id::BOT_GOAL_CLEAR, "bot_goal_clear", &[Team], Some("bots.orders"), Queued, Named),
    // `p.unit`: the player's unit, the roster's (the player datum's unit,
    // as `player_of` reads it the other way), or none. A dead player's
    // body stays its unit until the next spawn, so a kill's handler names
    // where the victim fell: the place Headhunter drops its skulls at
    // (`spawn_objective(tag, victim_unit, team)`).
    read(id::UNIT_OF, "unit_of", &[Player], Object, Named),
    // A flag's marker drawn in play in its play form, in a team's colour
    // (`none`: neutral), and taken off: at most sixteen at once, kept in the
    // VM's state (`vm::RulesExt::markers`) as the shown areas are
    // (`game::rules::world::walls`). A display only, so no capability.
    act(id::SHOW_MARKER, "show_marker", &[Object, Team], None, Now, Named),
    act(id::HIDE_MARKER, "hide_marker", &[Object], None, Now, Named),
    // `push(o, v)`: `v` added to the object's velocity, in world units a
    // second, queued to the tick boundary where the engine's own impulse
    // (`0xb77d0`) gives the object and its physics body the velocity and
    // wakes it. A push past [`PUSH_SPEED`] is a refused call ([`pushed`]).
    act(id::PUSH, "push", &[Object, Fixed, Fixed, Fixed], Some("objects.move"), Queued, Named),
    // The match's clock (`crate::sun`): the script's, else the game type's
    // settings'. The VM keeps a script's in its state (`vm::RulesExt::sun`)
    // and answers the read from it; the host puts the sun there on every
    // machine (`game_core::match_sun`). Seen with Evolve lighting; Retail
    // lighting keeps the light baked into the level.
    vm(id::TIME_OF_DAY, "time_of_day", &[], Fixed),
    act(id::SET_TIME_OF_DAY, "set_time_of_day", &[Fixed, Fixed], Some("sky.time"), Now, Named),
    act(id::RESET_TIME_OF_DAY, "reset_time_of_day", &[], Some("sky.time"), Now, Named),
    // `title(text)`: the game's timed centred line, for everyone, three
    // seconds (`game_core::hud_kit::title`). A show cue, as `message` is.
    act(id::TITLE, "title", &[Text], Some("hud.message"), Now, Named),
    // `set_checkpoint()`: where each living player stands is kept in the
    // VM's state (`vm::RulesExt::checkpoint`), and the spawn chooser's hooks
    // keep their spawns to the starting locations nearest it. The match
    // plays on: the engine's own save is of the whole world, which a
    // networked match cannot put back.
    act(id::SET_CHECKPOINT, "set_checkpoint", &[], Some("player.spawn"), Now, Named),
    // `damage(o, part)`: `part` of a full body taken from the object's
    // health, shields or not, queued to the tick boundary
    // (`game::rules::world::damage`). At nothing left the object goes the
    // way the engine kills one.
    act(id::DAMAGE, "damage", &[Object, Fixed], Some("objects.damage"), Queued, Named),
    // `set_locked(o, locked)`: a machine of the map that nothing works,
    // until it is let go or the round ends: no switch, nobody who walks up
    // to it, and no `set_open` or `set_position`. Any other object has
    // nobody but the script to move it, and is left alone.
    act(id::SET_LOCKED, "set_locked", &[Object, Bool], Some("objects.move"), Now, Named),
    // `set_position(o, part)`: a machine of the map (a lift) sent to a part
    // of the way along its own travel, 0 to 1.
    act(id::SET_POSITION, "set_position", &[Object, Fixed], Some("objects.move"), Now, Named),
    // `drop_squad(s, class, n, at)`: `place_squad` by the class's drop ship.
    // It flies in, unloads at the place and leaves; a squad for a ship that
    // is out waits for it (`game::rules::world::drop_ships`).
    act(id::DROP_SQUAD, "drop_squad", &[Squad, Class, Int, Label], Some("ai.squads"), Queued, Named),
    // `play_cinematic(name)`: a cinematic of the map, by its script, on
    // every machine at once. A show cue, as `title` is; the match plays on
    // under it (`game::rules::world::cinematics`).
    act(id::PLAY_CINEMATIC, "play_cinematic", &[Text], Some("hud.message"), Now, Named),
    // `level_squad(name)`: a squad of the level's own, by its name in the
    // scenario, as a value past the kit's slots (`ty::MAX_LEVEL_SQUADS`).
    // The host numbers those a script names and refuses at the start one the
    // map lacks (`game::rules::world::squads`).
    read(id::LEVEL_SQUAD, "level_squad", &[Text], Squad, Named),
    // `spawn_squad(s)`: such a squad as the level places it: who it is, how
    // many and where.
    act(id::SPAWN_SQUAD, "spawn_squad", &[Squad], Some("ai.squads"), Queued, Named),
    // `order_squad(s, order)`: an order of the level, by its name, for any
    // squad. The next one, or a `hunt`, takes its place.
    act(id::ORDER_SQUAD, "order_squad", &[Squad, Text], Some("ai.squads"), Queued, Named),
];

/// The most bytes the name of a squad or an order of the level has.
pub const AI_NAME: usize = 31;

/// The argument of `entry` that names a squad or an order of the level.
/// It is written in the call, so a host can find it before the match.
pub fn ai_name_arg(entry: u16) -> Option<usize> {
    match entry {
        id::LEVEL_SQUAD => Some(0),
        id::ORDER_SQUAD => Some(1),
        _ => None,
    }
}

/// Why `name` cannot be a squad's or an order's, if it cannot.
pub fn ai_name_fault(name: &str) -> Option<String> {
    let fits = !name.is_empty() && name.len() <= AI_NAME && !name.chars().any(char::is_control);
    (!fits).then(|| format!("the name of a squad or an order is 1 to {AI_NAME} characters"))
}

/// The fastest a `push` is and leaves an object, in world units a second.
pub const PUSH_SPEED: i32 = 50;

/// An object's velocity after a `push`, all 16.16 world units a second: the
/// two added, held to [`PUSH_SPEED`]. A push past it is refused, with why.
pub fn pushed(now: [i32; 3], by: [i32; 3]) -> Result<[i32; 3], String> {
    let limit = fixed::from_int(PUSH_SPEED);
    let length = |v: [i32; 3]| fixed::length(v[0], v[1], v[2]);
    if length(by) > limit {
        return Err(format!(
            "a push of {:.2} world units a second is over {PUSH_SPEED}",
            f64::from(length(by)) / f64::from(fixed::ONE)
        ));
    }
    let sum: [i32; 3] = std::array::from_fn(|k| now[k].saturating_add(by[k]));
    let speed = length(sum);
    if speed <= limit {
        return Ok(sum);
    }
    Ok(sum.map(|v| (i64::from(v) * i64::from(limit) / i64::from(speed)) as i32))
}

/// An object's health after a `damage` of `part`, both 16.16 of a full
/// body: never above what it was, and none below zero.
pub fn hurt(health: i32, part: i32) -> i32 {
    health.max(0).saturating_sub(part.clamp(0, fixed::ONE)).max(0)
}

/// The word `message(to, text)` takes for everyone.
pub const EVERYONE: &str = "all";

/// The name the language spells an entry with: `message` for each of the
/// three forms of `message(to, text)`, `mark` for each of the audience
/// forms of `mark(wp, at, to)`, its own name for the rest.
pub fn spelled(e: &Entry) -> &'static str {
    match e.id {
        id::MESSAGE_TEAM | id::MESSAGE_ALL => "message",
        id::MARK_PLAYER | id::MARK_TEAM => "mark",
        _ => e.name,
    }
}

/// An entry a script names only through another's spelling: the team and
/// everyone forms of `message`, the audience forms of `mark`, and the
/// `fmt_*` entries of its holes. Completion leaves it out, and calling it
/// by its own name is an unknown function.
pub fn is_form(e: &Entry) -> bool {
    spelled(e) != e.name || Hole::of_entry(e.id).is_some()
}

/// Whether `entry` is one of the three forms of `message(to, text)`.
pub fn is_message(entry: u16) -> bool {
    matches!(entry, id::MESSAGE | id::MESSAGE_TEAM | id::MESSAGE_ALL)
}

/// Whether `entry` writes the show state: a widget's or a waypoint's.
pub fn is_show(entry: u16) -> bool {
    is_mark(entry)
        || matches!(
            entry,
            id::UNMARK
                | id::HUD_VALUE
                | id::HUD_FILL
                | id::HUD_STYLE
                | id::HUD_TEXT
                | id::HUD_SHOW
                | id::HUD_VALUE_FOR
        )
}

/// Whether `entry` is one of the three forms of `mark(wp, at, to)`.
pub fn is_mark(entry: u16) -> bool {
    matches!(entry, id::MARK | id::MARK_PLAYER | id::MARK_TEAM)
}

/// The values one message shows at most.
pub const MAX_HOLES: usize = 4;

/// The type of a message hole. A message template stores each hole as its
/// word (`{player} scored, {int} to go`); `{{` and `}}` are a brace.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Hole {
    Player,
    Team,
    Int,
    /// Ticks, shown as minutes and seconds ([`show_time`]).
    Time,
    /// An enum variant, shown by its name.
    Enum,
}

impl Hole {
    pub const ALL: [Hole; 5] = [Hole::Player, Hole::Team, Hole::Int, Hole::Time, Hole::Enum];

    /// The word a template stores the hole as.
    pub fn word(self) -> &'static str {
        match self {
            Hole::Player => "player",
            Hole::Team => "team",
            Hole::Int => "int",
            Hole::Time => "time",
            Hole::Enum => "enum",
        }
    }

    pub fn from_word(word: &str) -> Option<Hole> {
        Hole::ALL.into_iter().find(|h| h.word() == word)
    }

    /// The `fmt_*` entry that queues a value for the hole.
    pub fn entry(self) -> u16 {
        match self {
            Hole::Player => id::FMT_PLAYER,
            Hole::Team => id::FMT_TEAM,
            Hole::Int => id::FMT_INT,
            Hole::Time => id::FMT_TIME,
            Hole::Enum => id::FMT_ENUM,
        }
    }

    /// The hole a `fmt_*` entry queues a value for.
    pub fn of_entry(entry: u16) -> Option<Hole> {
        Hole::ALL.into_iter().find(|h| h.entry() == entry)
    }
}

/// A piece of a message's text: literal text (braces unescaped), or a hole
/// with the text inside its braces and the char offset of its `{`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece<'a> {
    Lit(String),
    Hole { inner: &'a str, at: usize },
}

/// Why a message's text does not split into pieces: a `{` with no `}`, or
/// a `}` that closes nothing, at a char offset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PieceError {
    Open(usize),
    Close(usize),
}

/// Splits a message's text at its holes: `{x}` is a hole, and `{{` and
/// `}}` are a brace.
pub fn pieces(text: &str) -> Result<Vec<Piece<'_>>, PieceError> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut out = Vec::new();
    let mut lit = String::new();
    let mut i = 0;
    while i < chars.len() {
        let (byte, c) = chars[i];
        let next = chars.get(i + 1).map(|&(_, n)| n);
        match c {
            '{' | '}' if next == Some(c) => {
                lit.push(c);
                i += 2;
            }
            '{' => {
                let Some(close) = chars[i + 1..].iter().position(|&(_, n)| n == '{' || n == '}') else {
                    return Err(PieceError::Open(i));
                };
                let end = i + 1 + close;
                if chars[end].1 != '}' {
                    return Err(PieceError::Open(i));
                }
                if !lit.is_empty() {
                    out.push(Piece::Lit(std::mem::take(&mut lit)));
                }
                out.push(Piece::Hole {
                    inner: &text[byte + 1..chars[end].0],
                    at: i,
                });
                i = end + 1;
            }
            '}' => return Err(PieceError::Close(i)),
            c => {
                lit.push(c);
                i += 1;
            }
        }
    }
    if !lit.is_empty() {
        out.push(Piece::Lit(lit));
    }
    Ok(out)
}

/// Literal text as a template writes it: each brace doubled.
pub fn escape(text: &str) -> String {
    text.replace('{', "{{").replace('}', "}}")
}

/// The holes of a stored template, in order; `None` when a brace is
/// unpaired, a hole's word is no [`Hole`], or it has more than
/// [`MAX_HOLES`].
pub fn holes(template: &str) -> Option<Vec<Hole>> {
    let mut out = Vec::new();
    for p in pieces(template).ok()? {
        if let Piece::Hole { inner, .. } = p {
            out.push(Hole::from_word(inner)?);
        }
    }
    (out.len() <= MAX_HOLES).then_some(out)
}

/// A template with its holes filled by `values`, in order. A hole with no
/// value shows its word in braces; a text that is no template shows as
/// it is.
pub fn fill(template: &str, values: &[String]) -> String {
    let Ok(list) = pieces(template) else {
        return template.to_string();
    };
    let mut out = String::new();
    let mut next = values.iter();
    for p in list {
        match p {
            Piece::Lit(s) => out.push_str(&s),
            Piece::Hole { inner, .. } => match next.next() {
                Some(v) => out.push_str(v),
                None => {
                    out.push('{');
                    out.push_str(inner);
                    out.push('}');
                }
            },
        }
    }
    out
}

/// Ticks as a message shows a time: whole seconds, rounded down, as
/// `m:ss`; a negative time shows as `0:00`.
pub fn show_time(ticks: i32) -> String {
    let s = ticks.max(0) / TICKS_PER_SECOND;
    format!("{}:{:02}", s / 60, s % 60)
}

/// The parameters an entry's signature shows, as the language spells them.
pub fn params(e: &Entry) -> Vec<String> {
    match e.id {
        id::MESSAGE | id::MESSAGE_TEAM | id::MESSAGE_ALL => {
            vec![format!("to: player | team | {EVERYONE}"), "text: text".into()]
        }
        _ => e.args.iter().map(|t| t.name().to_string()).collect(),
    }
}

/// The entry numbered `id` in `api`.
pub fn entry(id: u16, api: u16) -> Option<&'static Entry> {
    ENTRIES.get(id as usize).filter(|e| e.since <= api)
}

/// The entry the language calls `name`. For `message` it is the player
/// form; the compiler picks the form by the first argument.
pub fn entry_named(name: &str) -> Option<&'static Entry> {
    ENTRIES.iter().find(|e| e.name == name && !is_form(e))
}

/// Retail record fields a script reads as `variant.<name>`, with the type
/// it reads them as. The host maps each onto `variants::record`. New
/// fields are appended: a blob names a field by its index.
///
/// The per-engine fields read the type area (`+0xf0..+0x10c`), whose
/// meaning depends on the engine; each names its `record::SettingId` and
/// offset. Meanings marked inferred come from the editor's page labels
/// against `record::field` (docs/formats/variants/variants.md), not from a reader.
pub const VARIANT_FIELDS: &[(&str, Ty)] = &[
    ("team_play", Ty::Bool),
    ("score_limit", Ty::Int),
    ("time_limit", Ty::Int),
    ("lives", Ty::Int),
    ("respawn_time", Ty::Int),
    ("friendly_fire", Ty::Bool),
    ("rounds", Ty::Int),
    // Oddball: setting 43, i16 `+0xf4`, 0..3 (inferred: Ball Count).
    ("oddball_ball_count", Ty::Int),
    // King: setting 40, i16 `+0xf4`, seconds until the hill moves, 0 never
    // (the KotH globals' `+0x1a4` counts it, bots.md 3.7).
    ("king_moving_hill", Ty::Int),
    // CTF and Assault: settings 50 and 59, i32 `+0x104`, 0..2; 1 is one
    // flag or one bomb (`G+0x240 == 1`, bots.md 3.7).
    ("ctf_flag_type", Ty::Int),
    // CTF and Assault: settings 54 and 61, i32 `+0xf4`, seconds
    // (inferred: Flag Reset Time, Bomb Reset Time).
    ("ctf_reset_time", Ty::Int),
    // CTF and Assault: settings 53 and 62, type-area bit 3 (inferred: Flag
    // Touch Return, Bomb Touch Return).
    ("ctf_touch_return", Ty::Bool),
    // CTF: setting 52, type-area bit 2 (inferred: Flag At Home To Score).
    ("ctf_flag_at_home", Ty::Bool),
    // Assault: setting 63, i16 `+0x108`, seconds to arm (`G+0x244`,
    // bots.md 3.7).
    ("assault_arm_time", Ty::Int),
    // Territories: setting 74, i16 `+0xf0`, 1..8 (Territory Count).
    ("territories_count", Ty::Int),
    // Territories: setting 98, i16 `+0xf2`, seconds (inferred: the
    // contest time).
    ("territories_contest_time", Ty::Int),
    // The match's light, from the `hx` block (`settings::ExtField`): the
    // hour set (0 the map's own), whether the sun moves, and the minutes a
    // day takes (0 the usual pace).
    ("time_of_day", Ty::Int),
    ("day_night", Ty::Bool),
    ("day_length", Ty::Int),
];

/// The retail engines by name and index (`variants::record::GameType`):
/// the engine a script's record is on (`ir::Header::engine`) and the
/// engines an entry is made on (`Entry::hosts`). No script names one; see
/// `docs/formats/rules/game-types-without-carriers.md`.
pub const CARRIERS: &[(&str, u8)] = &[
    ("ctf", 1),
    ("slayer", 2),
    ("oddball", 3),
    ("king", 4),
    ("juggernaut", 7),
    ("territories", 8),
    ("assault", 9),
];

/// The tick rate `seconds(n)` multiplies by.
pub const TICKS_PER_SECOND: i32 = 30;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_are_numbered_by_index() {
        for (index, entry) in ENTRIES.iter().enumerate() {
            assert_eq!(entry.id as usize, index, "{}", entry.name);
        }
    }

    #[test]
    fn names_are_unique_and_caps_exist() {
        for (i, a) in ENTRIES.iter().enumerate() {
            for b in &ENTRIES[i + 1..] {
                assert_ne!(a.name, b.name);
            }
            if let Some(cap) = a.cap {
                assert!(capability(cap, API_VERSION).is_some(), "{cap}");
            }
            // The VM answers sees from a table populated by the named host
            // trace. Other VM built-ins are internal or await game support.
            if a.status == Status::VmOnly {
                assert_eq!(a.kind, Kind::VmOnly, "{}", a.name);
            }
            if a.id == id::SEES {
                assert_eq!((a.kind, a.status), (Kind::VmOnly, Status::Named));
            } else if a.kind == Kind::VmOnly {
                assert!(matches!(a.status, Status::VmOnly | Status::NotBuilt), "{}", a.name);
            }
            assert!(a.kind != Kind::Read || a.cap.is_none());
        }
        for (i, a) in CAPABILITIES.iter().enumerate() {
            for b in &CAPABILITIES[i + 1..] {
                assert_ne!(a.name, b.name);
            }
            assert_eq!(a.grantable, a.name.starts_with("forge."));
        }
    }

    /// A host uses `hud.superbounce` to turn its mode on. The capability
    /// table allows it in every kind of game.
    #[test]
    fn hud_objective_gates_its_four_entries() {
        let c = capability("hud.objective", API_VERSION).unwrap();
        assert!(!c.grantable);
        let gated: Vec<&str> = ENTRIES.iter().filter(|e| e.cap == Some(c.name)).map(|e| e.name).collect();
        assert_eq!(gated, ["objective", "objective_mark", "meter", "countdown"]);
        for name in &gated {
            let e = entry_named(name).unwrap();
            assert_eq!((e.kind, e.order, e.status), (Kind::Action, Order::Now, Status::Named), "{name}");
            assert_eq!(e.args[0], Team, "{name}");
        }
        assert_eq!(entry_named("countdown").unwrap().id, id::COUNTDOWN);
    }

    #[test]
    fn hud_superbounce_is_a_declared_host_feature() {
        let c = capability("hud.superbounce", API_VERSION).unwrap();
        assert!(!c.grantable);
        assert!(ENTRIES.iter().all(|e| e.cap != Some(c.name)));
        let req = vec![c.name.to_string()];
        assert_eq!(
            crate::policy::eligible(&req, API_VERSION),
            ["custom", "hopper", "ranked"]
        );
    }

    #[test]
    fn unknown_names_and_versions_are_absent() {
        assert!(capability("net.socket", API_VERSION).is_none());
        assert!(capability("forge.move", 0).is_none());
        assert!(entry(ENTRIES.len() as u16, API_VERSION).is_none());
        assert!(entry(id::SCORE, 0).is_none());
        assert!(!entry(id::SET_TEAM, 1).unwrap().status.hostable());
        assert!(entry(id::SCORE, 1).unwrap().status.hostable());
    }

    #[test]
    fn message_has_three_forms_under_one_name() {
        for f in [id::MESSAGE, id::MESSAGE_TEAM, id::MESSAGE_ALL] {
            let e = entry(f, API_VERSION).unwrap();
            assert_eq!(spelled(e), "message");
            assert_eq!(e.cap, Some("hud.message"));
            assert_eq!(params(e), ["to: player | team | all", "text: text"]);
        }
        assert_eq!(entry_named("message").unwrap().id, id::MESSAGE);
        assert_eq!(entry_named("message").unwrap().args, &[Player, Text]);
        assert!(entry_named("message_team").is_none());
        assert!(entry_named("message_all").is_none());
        assert!(!is_form(entry(id::SCORE, API_VERSION).unwrap()));
    }

    #[test]
    fn hole_entries_are_vm_built_ins_reached_through_message() {
        for h in Hole::ALL {
            let e = entry(h.entry(), API_VERSION).unwrap();
            assert_eq!(e.kind, Kind::VmOnly, "{}", e.name);
            assert_eq!(e.result, None, "{}", e.name);
            assert_eq!(e.cap, None, "{}", e.name);
            assert!(e.status.hostable(), "{}", e.name);
            assert!(is_form(e), "{}", e.name);
            assert_eq!(spelled(e), e.name);
            assert!(entry_named(e.name).is_none(), "{}", e.name);
            assert_eq!(Hole::of_entry(e.id), Some(h));
            assert_eq!(Hole::from_word(h.word()), Some(h));
        }
        assert_eq!(Hole::of_entry(id::MESSAGE), None);
        assert!(is_message(id::MESSAGE_ALL) && !is_message(id::FMT_INT));
    }

    #[test]
    fn templates_split_at_holes_and_doubled_braces() {
        assert_eq!(holes("{player} scored, {int} to go"), Some(vec![Hole::Player, Hole::Int]));
        assert_eq!(holes("no holes {{here}}"), Some(vec![]));
        assert_eq!(holes("{object}"), None);
        assert_eq!(holes("{int}{int}{int}{int}{int}"), None);
        assert_eq!(holes("open {player"), None);
        assert_eq!(pieces("a {b"), Err(PieceError::Open(2)));
        assert_eq!(pieces("a } b"), Err(PieceError::Close(2)));
        assert_eq!(pieces("{p {q}"), Err(PieceError::Open(0)));
        assert_eq!(
            pieces("é{p} x"),
            Ok(vec![
                Piece::Lit("é".into()),
                Piece::Hole { inner: "p", at: 1 },
                Piece::Lit(" x".into())
            ])
        );
        assert_eq!(escape("a{b}"), "a{{b}}");
        let filled = fill("{player} scored {{1}}, {int} to go", &["Ann".into(), "3".into()]);
        assert_eq!(filled, "Ann scored {1}, 3 to go");
        assert_eq!(fill("{player} and {team}", &["Ann".into()]), "Ann and {team}");
        assert_eq!(show_time(65 * TICKS_PER_SECOND + 29), "1:05");
        assert_eq!(show_time(-4), "0:00");
    }

    #[test]
    fn an_engine_routines_entry_is_hostable_on_its_carrier_only() {
        let roles = entry(id::ROLE_TRAITS, API_VERSION).unwrap();
        assert!(roles.status.hostable());
        assert!(roles.hostable_on(crate::SCRIPT_INDEX));
        assert!(CARRIERS.iter().all(|&(_, e)| roles.hostable_on(e)));
        let reset = entry(id::RESET_OBJECTIVE, API_VERSION).unwrap();
        assert!(reset.hostable_on(crate::SCRIPT_INDEX) && reset.hostable_on(1) && reset.hostable_on(3));
        // An entry with no carriers named is hostable on every one.
        let score = entry(id::SCORE, API_VERSION).unwrap();
        assert!(CARRIERS.iter().all(|&(_, e)| score.hostable_on(e)));
        assert!(!entry(id::SET_TEAM, API_VERSION).unwrap().hostable_on(2));
        assert_eq!(carrier_name(7), Some("juggernaut"));
        assert_eq!(carrier_name(5), None);
    }

    #[test]
    fn bot_orders_are_queued_hostable_and_gated() {
        for name in [
            "bot_go",
            "bot_hold",
            "bot_follow",
            "bot_attack",
            "bot_free",
            "bot_goal_attack",
            "bot_goal_defend",
            "bot_goal_hold",
            "bot_goal_clear",
        ] {
            let e = entry_named(name).unwrap();
            assert_eq!(e.kind, Kind::Action, "{name}");
            assert_eq!(e.order, Order::Queued, "{name}");
            assert_eq!(e.cap, Some("bots.orders"), "{name}");
            assert!(e.status.hostable(), "{name}");
        }
        assert_eq!(entry(id::BOT_HOLD, API_VERSION).unwrap().args, &[Player, Object]);
        assert_eq!(entry(id::BOT_FOLLOW, API_VERSION).unwrap().args, &[Player, Player]);
        assert_eq!(entry(id::BOT_FREE, API_VERSION).unwrap().args, &[Player]);
        assert_eq!(entry(id::BOT_GOAL_DEFEND, API_VERSION).unwrap().args, &[Team, Object]);
        assert_eq!(entry(id::BOT_GOAL_CLEAR, API_VERSION).unwrap().args, &[Team]);
        let c = capability("bots.orders", API_VERSION).unwrap();
        assert!(!c.grantable);
        assert_eq!(
            crate::policy::eligible(&[c.name.to_string()], API_VERSION),
            ["custom", "hopper", "ranked"]
        );
    }

    #[test]
    fn audio_builds_its_entries() {
        for name in ["sound_to", "sound_to_team", "sound_to_all"] {
            let e = entry_named(name).unwrap();
            assert_eq!(e.kind, Kind::Action, "{name}");
            assert_eq!(e.order, Order::Queued, "{name}");
            assert_eq!(e.cap, Some("audio.play"), "{name}");
            assert!(e.status.hostable(), "{name}");
            assert_eq!(e.args[0], Tag, "{name}");
        }
        assert_eq!(entry(id::SOUND_TO, API_VERSION).unwrap().args, &[Tag, Player]);
        assert_eq!(entry(id::SOUND_TO_TEAM, API_VERSION).unwrap().args, &[Tag, Team]);
        assert_eq!(entry(id::SOUND_TO_ALL, API_VERSION).unwrap().args, &[Tag]);
        let e = entry_named("sound_at").unwrap();
        assert_eq!((e.id, e.order, e.args), (id::SOUND_AT, Order::Queued, &[Tag, Fixed, Fixed, Fixed][..]));
        assert!(e.status.hostable());
        let e = entry_named("announce").unwrap();
        assert_eq!((e.id, e.order, e.args), (id::ANNOUNCE, Order::Queued, &[Text, Player][..]));
        assert!(e.status.hostable());
        // Music is the VM's state, so its calls take effect at once.
        for (name, args) in [("music", &[Tag][..]), ("music_stop", &[])] {
            let e = entry_named(name).unwrap();
            assert_eq!((e.order, e.args, e.cap), (Order::Now, args, Some("audio.play")), "{name}");
            assert!(e.status.hostable(), "{name}");
        }
        let e = entry_named("say").unwrap();
        assert_eq!((e.order, e.args, e.cap), (Order::Queued, &[Object, Text][..], Some("audio.play")));
        assert!(e.status.hostable());
        let c = capability("audio.play", API_VERSION).unwrap();
        assert!(!c.grantable);
        assert_eq!(
            crate::policy::eligible(&[c.name.to_string()], API_VERSION),
            ["custom", "hopper", "ranked"]
        );
    }

    #[test]
    fn the_time_of_day_is_gated_by_sky_time_and_reading_it_is_not() {
        let read = entry(id::TIME_OF_DAY, API_VERSION).unwrap();
        assert_eq!((read.name, read.kind, read.result, read.cap), ("time_of_day", Kind::VmOnly, Some(Fixed), None));
        for (name, args) in [("set_time_of_day", &[Fixed, Fixed][..]), ("reset_time_of_day", &[])] {
            let e = entry_named(name).unwrap();
            assert_eq!((e.order, e.args, e.cap), (Order::Now, args, Some("sky.time")), "{name}");
            assert!(e.status.hostable() && e.hosts.is_none(), "{name}");
        }
        let c = capability("sky.time", API_VERSION).unwrap();
        assert!(!c.grantable);
        assert_eq!(
            crate::policy::eligible(&[c.name.to_string()], API_VERSION),
            ["custom", "hopper", "ranked"]
        );
        for field in ["time_of_day", "day_night", "day_length"] {
            assert!(VARIANT_FIELDS.iter().any(|(n, _)| *n == field), "{field}");
        }
    }

    #[test]
    fn the_title_the_checkpoint_and_the_damage_are_gated_and_named() {
        for (name, id, args, cap, order) in [
            ("title", id::TITLE, &[Text][..], "hud.message", Order::Now),
            ("play_cinematic", id::PLAY_CINEMATIC, &[Text], "hud.message", Order::Now),
            ("set_checkpoint", id::SET_CHECKPOINT, &[], "player.spawn", Order::Now),
            ("damage", id::DAMAGE, &[Object, Fixed], "objects.damage", Order::Queued),
        ] {
            let e = entry_named(name).unwrap();
            assert_eq!((e.id, e.args, e.cap, e.order), (id, args, Some(cap), order), "{name}");
            assert!(e.status.hostable() && e.hosts.is_none(), "{name}");
            assert!(!capability(cap, API_VERSION).unwrap().grantable, "{name}");
        }
        const HALF: i32 = fixed::ONE / 2;
        assert_eq!((hurt(fixed::ONE, HALF), hurt(HALF, fixed::ONE)), (HALF, 0));
        assert_eq!((hurt(HALF, -HALF), hurt(HALF, 0), hurt(-1, HALF)), (HALF, HALF, 0), "it does not heal");
    }

    #[test]
    fn a_squad_of_the_level_is_named_and_acting_on_it_is_gated() {
        let named = entry_named("level_squad").unwrap();
        assert_eq!((named.id, named.kind, named.args), (id::LEVEL_SQUAD, Kind::Read, &[Text][..]));
        assert_eq!((named.result, named.cap), (Some(Squad), None));
        for (name, args) in [("spawn_squad", &[Squad][..]), ("order_squad", &[Squad, Text])] {
            let e = entry_named(name).unwrap();
            assert_eq!((e.args, e.cap, e.order), (args, Some("ai.squads"), Order::Queued), "{name}");
            assert!(e.status.hostable() && e.hosts.is_none(), "{name}");
        }
        assert!(ai_name_fault("Hold the hall").is_none());
        for bad in ["", "a\nb", "a name that is longer than the 31 the scenario holds"] {
            assert!(ai_name_fault(bad).is_some(), "{bad:?}");
        }
    }

    #[test]
    fn next_round_is_gated_by_game_rounds_and_named() {
        let e = entry_named("next_round").unwrap();
        assert_eq!(e.id, id::NEXT_ROUND);
        assert_eq!(e.kind, Kind::Action);
        assert_eq!(e.cap, Some("game.rounds"));
        assert_eq!(e.order, Order::Now);
        assert_eq!(e.status, Status::Named);
        assert_eq!(e.args, &[Team]);
        assert!(e.hostable_on(0));
        let c = capability("game.rounds", API_VERSION).unwrap();
        assert!(!c.grantable);
        assert_eq!(
            crate::policy::eligible(&[c.name.to_string()], API_VERSION),
            ["custom", "hopper", "ranked"]
        );
    }

    #[test]
    fn objects_in_motion_are_gated_by_objects_move() {
        for name in ["teleport", "move_to", "stop", "set_open", "set_locked", "set_position", "push"] {
            let e = entry_named(name).unwrap();
            assert_eq!(e.kind, Kind::Action, "{name}");
            assert_eq!(e.cap, Some("objects.move"), "{name}");
            assert!(e.status.hostable(), "{name}");
        }
        assert_eq!(entry_named("teleport").unwrap().order, Order::Queued);
        assert_eq!(entry_named("push").unwrap().order, Order::Queued);
        assert_eq!(entry(id::PUSH, API_VERSION).unwrap().args, &[Object, Fixed, Fixed, Fixed]);
        assert_eq!(entry_named("move_to").unwrap().order, Order::Now);
        assert_eq!(entry_named("set_open").unwrap().order, Order::Now);
        for (name, id, args) in [
            ("set_open", id::SET_OPEN, &[Object, Bool]),
            ("set_locked", id::SET_LOCKED, &[Object, Bool]),
            ("set_position", id::SET_POSITION, &[Object, Fixed]),
        ] {
            let e = entry_named(name).unwrap();
            assert_eq!((e.id, e.args, e.order), (id, &args[..], Order::Now), "{name}");
        }
        assert_eq!(entry(id::TELEPORT, API_VERSION).unwrap().args, &[Object, Fixed, Fixed, Fixed]);
        assert_eq!(entry(id::MOVE_TO, API_VERSION).unwrap().args, &[Object, Fixed, Fixed, Fixed, Int]);
        for name in ["object_pos", "object_vel"] {
            let e = entry_named(name).unwrap();
            assert_eq!((e.kind, e.result, e.cap), (Kind::Read, Some(Fixed), None), "{name}");
            assert_eq!(e.args, &[Object, Int], "{name}");
        }
        let len = entry(id::VEC_LENGTH, API_VERSION).unwrap();
        assert_eq!((len.kind, len.result), (Kind::VmOnly, Some(Fixed)));
    }

    #[test]
    fn a_push_adds_to_the_velocity_and_is_held_to_its_speed() {
        let v = |x, y, z| [fixed::from_int(x), fixed::from_int(y), fixed::from_int(z)];
        assert_eq!(pushed(v(1, 0, -2), v(0, 3, 5)), Ok(v(1, 3, 3)));
        assert_eq!(pushed(v(0, 0, 0), v(0, 0, 50)), Ok(v(0, 0, 50)), "the bound itself");
        let why = pushed(v(0, 0, 0), v(30, 40, 1)).unwrap_err();
        assert!(why.contains("is over 50"), "{why}");
        // Two in the bound that add up past it: the direction is kept.
        assert_eq!(pushed(v(30, 0, 0), v(30, 0, 0)), Ok(v(50, 0, 0)));
        assert_eq!(pushed(v(60, 80, 0), v(0, 0, 0)), Ok(v(30, 40, 0)));
        assert!(pushed([i32::MAX; 3], v(1, 1, 1)).is_ok(), "no overflow");
    }

    #[test]
    fn physics_reads_are_named_and_have_no_entry_capability() {
        for name in ["airborne", "crouching", "primed"] {
            let e = entry_named(name).unwrap();
            assert_eq!((e.kind, e.result, e.cap), (Kind::Read, Some(Bool), None), "{name}");
            assert_eq!(e.args, &[Player], "{name}");
            assert_eq!(e.status, Named, "{name}");
        }
        let sees = entry(id::SEES, API_VERSION).unwrap();
        assert_eq!((sees.kind, sees.result, sees.cap), (Kind::VmOnly, Some(Bool), None));
        assert_eq!(sees.args, &[Object, Object]);
        assert_eq!(sees.status, Named);
        assert!(entry_named("launch").is_none(), "R9 is open");
    }

    #[test]
    fn ticks_held_is_the_vms_over_the_hosts_zone_test() {
        let e = entry(id::TICKS_HELD, API_VERSION).unwrap();
        assert_eq!(e.kind, Kind::VmOnly);
        assert_eq!(e.status, Status::VmOnly);
        assert!(e.status.hostable());
        assert_eq!(e.args, &[Object, Team]);
        // The zone reads and the loadout are made by a host too.
        for name in ["inside", "player_of", "set_loadout"] {
            assert!(entry_named(name).unwrap().status.hostable(), "{name}");
        }
    }

    /// The two-team Firefight entries hold 70 to 74, after the bot orders
    /// (65 to 69), and no other entry shares a number or a name with them:
    /// a compiled Firefight blob names them by number.
    #[test]
    fn two_team_firefight_entries_keep_70_to_74() {
        let ours = [
            (id::ZONE_TEAM_DISTANCE, "zone_team_distance"),
            (id::FF_TARGET, "ff_target"),
            (id::FF_TEAM_LIVES, "ff_team_lives"),
            (id::FF_PLAYER_SCORE, "ff_player_score"),
            (id::FF_TEAM_FINISH, "ff_team_finish"),
        ];
        for (n, (number, name)) in (70u16..).zip(ours) {
            assert_eq!(number, n, "{name}");
            let e = entry(number, API_VERSION).unwrap();
            assert_eq!((e.id, e.name), (n, name));
            let same: Vec<_> = ENTRIES
                .iter()
                .filter(|o| o.id == number || o.name == name)
                .map(|o| o.name)
                .collect();
            assert_eq!(same, [name], "entry {n} is {name} alone");
        }
        assert_eq!(id::BOT_FREE, 69, "the bot orders end just before");
        for name in [
            "ff_target",
            "ff_team_lives",
            "ff_player_score",
            "ff_team_finish",
        ] {
            assert_eq!(
                entry_named(name).unwrap().cap,
                Some("firefight.director"),
                "{name}"
            );
        }
    }
}
