// Wire types for the h2 live service, following docs/live/live-server/api/live-api.md.
// Optional fields are the ones the doc marks with `?`.

import type { DedicatedHostFields } from "../lib/hosts";

export type Xuid = string;
export type GameId = string;

export interface WireEvent<T = unknown> {
  position: number;
  stream: string;
  version: number;
  type: string;
  at: string;
  data: T;
  author?: string;
  kid?: string;
  jws?: string;
  /** Element of a batch JWS (an array payload) this event is. */
  jws_index?: number;
  hash?: string;
}

export interface GamePlayer {
  index: number;
  name: string;
  xuid?: Xuid | null;
  team: number;
  local?: boolean;
  /** Emblem and colours read from the game (palette indices), when known. */
  appearance?: import("../lib/gameart").Appearance | null;
  /** A Clanker bot (docs/live/bots/bots.md §6): shown with a BOT mark, never
   *  linked to a player page, and kept out of career stats. A rostered bot
   *  has a server-issued `xuid`; a host's own has none. */
  bot?: boolean | null;
}

/** The animation a unit plays: its name in the unit's graph
 *  (`combat:rifle:any:idle`) and the frame, fractional between ticks. */
export interface FrameAnim {
  name: string;
  frame: number;
}

export interface FramePlayer {
  index: number;
  alive: boolean;
  pos: [number, number, number];
  yaw: number;
  vehicle?: string | null;
  /** The player's biped: "spartan" or "elite" (others draw as a spartan). */
  species?: string | null;
  /** Unit aim direction in game coordinates (z up). */
  aim?: [number, number, number] | null;
  /** The held weapon's tag stem, lower case: "battle_rifle", "smg". */
  weapon?: string | null;
  /** Shots the held weapon fired since this player's previous frame. */
  shots?: number | null;
  /** "stand" | "crouch" | "airborne" | "vehicle" | "dead". */
  stance?: string | null;
  /** Horizontal speed, game units a second. */
  speed?: number | null;
  /** One-shot actions since the previous frame, oldest first: "grenade", "melee", "reload", "jump", "switch", "pickup". */
  actions?: string[] | null;
  /** "frag" | "plasma". */
  grenade?: string | null;
  /** Velocity, game units a second (version 3). */
  vel?: [number, number, number] | null;
  /** Shots by tick: bit k is a shot k ticks before this frame's tick. */
  fire?: number | null;
  /** Body vitality, 0..1. */
  body?: number | null;
  /** Shield vitality, 0..4 (overshield above 1). */
  shield?: number | null;
  /** The seat in its vehicle (the vehicle's seat index). */
  seat?: number | null;
  /** Ticks before this frame's tick of each of `actions`, when known. */
  actions_ago?: number[] | null;
  /** The animation it plays (version 4). */
  anim?: FrameAnim | null;
  /** Where they were a tick before the frame's (packed version 9). */
  mid?: FrameMid | null;
  /** Active camouflage: 1 fading, 2 mostly there, 3 full; absent when off. */
  camo?: number | null;
}

/** A player's sample from the tick before a frame's, between it and the frame before. */
export interface FrameMid {
  pos: [number, number, number];
  yaw: number;
  aim?: [number, number, number] | null;
}

/** A vehicle anywhere in the world. A player's or actor's `vehicle` is its `id`. */
export interface FrameVehicle {
  id: string;
  /** The vehicle tag's stem: "warthog", "ghost". */
  kind: string;
  pos: [number, number, number];
  /** Unit vectors, game coordinates (z up). */
  forward: [number, number, number];
  up: [number, number, number];
  /** Someone is in it; absent (older senders) means occupied. */
  occupied?: boolean;
  /** The vehicle it is mounted on, when it is a turret (the Warthog's
   *  chaingun, the Scorpion's cannon): its `pos`, `forward` and `up` are
   *  then relative to that one. */
  parent?: string | null;
  /** Where it aims (a turret), game coordinates. */
  aim?: [number, number, number] | null;
  /** Velocity, game units a second, as players' and actors' `vel` (version 6). */
  vel?: [number, number, number] | null;
}

/** A projectile in flight that a viewer can see fly: grenades, rockets,
 *  plasma, needles (slower than 100 units a second; faster ones live a
 *  tick or two and are drawn from `fire` and `aim`). Version 6. */
export interface FrameProjectile {
  /** The object id: new each throw or shot, gone when it detonates. */
  id: string;
  /** The `proj` tag's stem: "frag_grenade", "plasma_grenade", "rocket", ... or "unknown". */
  kind: string;
  /** World position; with `parent`, that object's position. */
  pos: [number, number, number];
  /** Velocity, game units a second; absent when stuck. */
  vel?: [number, number, number] | null;
  /** What it is stuck to (a plasma grenade on a unit or vehicle): that
   *  object's id as players, actors and vehicles carry it. */
  parent?: string | null;
}

/** A weapon or equipment lying loose that no placement or netgame spawn
 *  made (those are `objects`): a dropped gun, flag, ball or bomb. Version 6. */
export interface FrameItem {
  id: string;
  /** The `weap` tag's stem ("flag", "ball", "assault_bomb", "battle_rifle"), or with `equipment` the `eqip`'s; "unknown" when not known. */
  kind: string;
  pos: [number, number, number];
  forward: [number, number, number];
  up: [number, number, number];
  /** An `eqip` tag (grenades, powerups), not a `weap`. */
  equipment?: boolean;
}

/** Damage dealt: "p<index>" for players, else an object id. */
export interface FrameHit {
  from?: string | null;
  to?: string | null;
  weapon?: string | null;
  pos: [number, number, number];
  /** Body plus shield, as fractions of the victim's vitality. */
  amount?: number | null;
  /** "bullet", "explosion", "grenade", "melee", "fall", "collision", "vehicle", ... */
  kind?: string | null;
  /** Ticks before the frame's tick the hit landed (version 3). */
  ago?: number | null;
}

/** A door, elevator, the scarab, ...: map.glb's `machines` child `node`. */
export interface FrameMachine {
  node?: string | null;
  id: string;
  kind: string;
  pos: [number, number, number];
  forward: [number, number, number];
  up: [number, number, number];
  /** Device position 0..1. */
  position?: number | null;
}

/** An AI-controlled biped (campaign); only living ones are sent. */
export interface FrameActor {
  id: string;
  /** The biped tag's stem: "grunt", "marine", "elite". */
  species: string;
  pos: [number, number, number];
  yaw: number;
  aim?: [number, number, number] | null;
  weapon?: string | null;
  shots?: number | null;
  /** "covenant", "human", "flood", "sentinel", "prophet", "player", or a team index as text. */
  team?: string | null;
  vehicle?: string | null;
  stance?: string | null;
  speed?: number | null;
  actions?: string[] | null;
  grenade?: string | null;
  /** Velocity, game units a second (version 3). */
  vel?: [number, number, number] | null;
  /** Shots by tick: bit k is a shot k ticks before this frame's tick. */
  fire?: number | null;
  /** Body vitality, 0..1. */
  body?: number | null;
  /** Shield vitality, 0..4 (overshield above 1). */
  shield?: number | null;
  /** The seat in its vehicle (the vehicle's seat index). */
  seat?: number | null;
  /** Ticks before this frame's tick of each of `actions`, when known. */
  actions_ago?: number[] | null;
  /** The animation it plays (version 4). */
  anim?: FrameAnim | null;
  /** Active camouflage, as a player's. */
  camo?: number | null;
}

/** A placed machine's travel, keyed by its scenario placement index. */
export interface MachinePosition {
  i: number;
  /** 0..255, where 255 is the end of the animation. */
  p: number;
}

export interface Frame {
  game_id: GameId;
  tick: number;
  players: FramePlayer[];
  vehicles?: FrameVehicle[];
  actors?: FrameActor[];
  hits?: FrameHit[];
  /** The structure BSP the game has loaded. */
  bsp?: number | null;
  machines?: FrameMachine[];
  machine_positions?: MachinePosition[];
  /** Scenario placements not where the scenario put them (moved or gone),
   *  every one each frame, by kind then index. */
  objects?: FrameObject[];
  /** A revert or restart happened just before this frame: the run it
   *  starts, by the engine tick it came back to (version 3). */
  cut?: number | null;
  /** A campaign cinematic is playing: the frame has no players, actors,
   *  vehicles, hits, machines or objects to draw, only its tick and BSP
   *  (packed version 5; every version 6 frame carries the bit). */
  cinematic?: boolean;
  /** Projectiles in flight (version 6). */
  projectiles?: FrameProjectile[];
  /** Full object census from an indexed film chunk. */
  film_world?: FilmWorld;
  film_effects?: FilmEffect[];
  /** Loose weapons and equipment (version 6). */
  items?: FrameItem[];
}

export type FilmVector = [number, number, number];

export interface FilmProp {
  id: string;
  /** Engine object class, e.g. proj, bloc, eqip. */
  class: string;
  kind: string;
  pos: FilmVector;
  forward: FilmVector;
  up: FilmVector;
}

export interface FilmEffect {
  /** Tick on the film playback clock. */
  tick: number;
  kind: "barrel" | "impact" | "blast" | "terminal";
  pos: FilmVector;
  /** Shooter aim, impact direction or terminal velocity as supplied by the engine. */
  direction?: FilmVector;
  unit?: string;
}

export interface FilmWorld {
  /** World poses for objects rendered separately from the level and units. */
  props: FilmProp[];
  hill: { index: number; corners: FilmVector[] } | null;
}

/** A scenario placement that moved (`p`, `f`, `u`) or is gone: map.glb's
 *  `scenario` child `{kind: k, index: i}`. */
export interface FrameObject {
  /** Film object occupying this placement, including its salt across respawns. */
  source?: Pick<FilmProp, "id" | "kind" | "class">;
  /** The placement's kind, as map.glb's scenario extras name it: "bipd",
   *  "vehi", "weap", "eqip", "scen", "mach", "ctrl", "lifi", "ssce", "bloc",
   *  "crea", or "netgame" (a multiplayer spawn). */
  k: string;
  i: number;
  p?: [number, number, number];
  f?: [number, number, number];
  u?: [number, number, number];
  gone?: boolean;
}

export interface PlayerScore {
  index: number;
  score: number;
  kills: number;
  deaths: number;
  assists: number;
}

export interface TeamScore {
  team: number;
  score: number;
}

export type KillKind = "kill" | "suicide" | "betrayal" | "world";

// Event payloads.
export interface AccountCreated { xuid: Xuid; gamertag: string }
/** A bot account issued by the server (stream `bot-<xuid>`, xuid in the 0x000B range). */
export interface BotIssued { xuid: Xuid; gamertag: string; persistent?: boolean; emblem?: unknown; colors?: unknown; personality?: unknown }
export interface GamertagReserved { xuid: Xuid }
export interface TitleFilePublished { title_id: string; name: string; sha256: string; size: number }
export interface PresenceData { xuid: Xuid; state?: string; game_id?: GameId | null; /** What the player is doing, e.g. "Co-op: Outskirts". */ activity?: string | null }
/** What kind of game it was, all optional (older senders leave them out;
 *  `gameKind` infers the kind). */
export interface GameKindFields {
  /** `custom`, `matchmaking` or `campaign`. */
  kind?: string | null;
  /** Matchmaking only: the playlist the game came from. */
  playlist?: string | null;
  playlist_id?: string | null;
  /** Campaign only: `easy`, `normal`, `heroic` or `legendary`. */
  difficulty?: string | null;
  /** Campaign only: co-op partners on other machines. */
  online?: boolean | null;
  /** Skulls that were on: sorted unique indices 0..14 (lib/skulls.ts).
   *  Absent when none were, and for older games. */
  skulls?: number[] | null;
}
export interface GameStarted extends GameKindFields, DedicatedHostFields {
  game_id: GameId;
  /** The author who started the game, `acct:<xuid>@<server>` (written by the server). */
  host?: string;
  /** The console's own name for itself, if it gave one. */
  console?: string;
  map: string;
  /** The map package played (docs/formats/content/maps.md §5); `map` is then its base map.
   *  Absent for retail maps. */
  map_id?: string;
  mode: "campaign" | "multiplayer" | string;
  variant?: string | null;
  team_play: boolean;
  score_limit?: number | null;
  time_limit_s?: number | null;
  /** Game tick the game started at. */
  tick?: number | null;
  players: GamePlayer[];
}
export interface PlayerJoined { player: GamePlayer }
export interface PlayerLeft { index: number }
export interface PlayerKilled {
  tick: number;
  /** The victim's position when it died. */
  pos?: [number, number, number] | null;
  victim: number;
  killer?: number | null;
  /** Killing damage source, including non-weapon causes such as a fall. */
  weapon?: string | null;
  headshot?: boolean | null;
  kind: KillKind;
}
/** A bounce off a superbounce crease; `chain` is its place in the chain,
 *  1 for a first bounce, and `monster` is true for a Monster bounce, absent
 *  otherwise (docs/live/superbounce/superbounce.md, "Recording"). */
export interface Superbounce { tick: number; player: number; chain: number; monster?: boolean }
/** A death falling out of or through the map while trying a bounce. */
export interface Bounced { tick: number; player: number; chain?: number }
/** A teabag: `player` crouched over the body of `victim`
 *  (docs/extensions/game/teabag.md). Neither earns `incel` in that game. */
export interface Teabag { tick: number; player: number; victim: number }
/** One of Halo 2's own medals, awarded by the game and reported by the host
 *  (docs/live/live-server/api/live-api.md, "Medals"). `medal` is its id ("double-kill").
 *  Our modes' medals (the bounce family, `incel`) are never events: Live
 *  works them out, and they reach the site through the game reads and the
 *  stats. */
export interface GameMedal { tick: number; player: number; medal: string }
export interface ScoreChanged { tick: number; players: PlayerScore[]; teams?: TeamScore[] | null }
/** `{team}` in team games, `{player}` (slot index) otherwise, null for a draw or quit. */
export type Winner = { team: number } | { player: number };

export interface GameEnded {
  tick: number;
  reason: "finished" | "quit" | "lost" | string;
  winner?: Winner | null;
  /** The final scoreboard. */
  players?: PlayerScore[] | null;
}

export type StreamMessage =
  | { kind: "event"; event: WireEvent }
  | { kind: "frame"; frame: Frame }
  | { kind: "caught_up"; position: number };

// REST shapes.
/** Every list: `next` is an opaque cursor (pass back as `?cursor=`),
 *  `position` the log head when it was read. */
export interface ListResponse<T> { items: T[]; next: string | null; position: number }

export interface InviteGrant { open_cap: number | null }

/** `bot` is true for a bot account (docs/live/bots/bots.md §6); absent for humans.
 *  `GET /v1/accounts` never lists bots; `GET /v1/accounts/{tag}` answers for one. */
export interface AccountSummary { xuid: Xuid; gamertag: string; created_at?: string; online?: boolean; admin?: boolean; bot?: boolean; invite_grant?: InviteGrant }

export interface PresenceEntry { xuid: Xuid; gamertag: string; state: string; game_id?: GameId | null; activity?: string | null; since: string }

export interface GameSummary extends GameKindFields, DedicatedHostFields {
  game_id: GameId;
  /** The base map's name, also for a modded game. */
  map: string;
  /** The map package played; absent for retail maps. */
  map_id?: string;
  mode: string;
  variant?: string | null;
  started_at: string;
  ended_at?: string | null;
  players: GamePlayer[];
  teams?: TeamScore[] | null;
  /** Every medal so far, one row per participant in join order (a seat
   *  taken again after a leave is a new row), only those with one; left out
   *  when the game has none. Bots included (no `xuid`). */
  medals?: GameMedalRow[];
}

/** One participant's medals in a game: counts by medal id. */
export interface GameMedalRow { player: number; name: string; xuid?: Xuid | null; medals: Record<string, number> }

/** `GET /v1/accounts/{gamertag or xuid}/medals`: the account's medals over
 *  every game it played, all time. */
export interface AccountMedals { xuid: Xuid; medals: Record<string, number>; position: number }

export interface KillRecord extends PlayerKilled { position?: number; at?: string }
export interface BounceRecord extends Superbounce { position?: number; at?: string }
export interface BouncedRecord extends Bounced { position?: number; at?: string }
export interface TeabagRecord extends Teabag { position?: number; at?: string }

/** `GET /v1/games/{id}`: the summary plus scoreboard and the last 50 kills.
 *  Fields past the summary are read when present. */
export interface GameDetail extends GameSummary {
  position?: number;
  scoreboard?: PlayerScore[];
  kills?: KillRecord[];
  /** The last 100 superbounces and the last 100 bounce deaths, oldest
   *  first; absent from servers before them. */
  bounces?: BounceRecord[];
  bounced?: BouncedRecord[];
  /** The last 100 teabags, oldest first; absent from servers before them. */
  teabags?: TeabagRecord[];
  /** Slots of players in the game who joined after its first kill: no
   *  `incel` for them. Absent when none. */
  joined_late?: number[];
  team_play?: boolean;
  score_limit?: number | null;
  time_limit_s?: number | null;
  console?: string | null;
  host?: string | null;
  tick?: number | null;
  last_tick?: number | null;
  winner?: Winner | null;
  end_reason?: string | null;
}

export interface AccountKeyEntry {
  kid: string;
  jwk: { kty: string; crv: string; x: string; kid?: string };
  valid_from: number | null;
  valid_to: number | null;
}

export interface MapLayer { z: [number, number]; polygons: [number, number][][] }
export interface MapOutline {
  map: string;
  bounds: { min: [number, number, number]; max: [number, number, number] };
  layers: MapLayer[];
}
