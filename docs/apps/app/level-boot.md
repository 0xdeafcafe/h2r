# Level boot: start a level directly

Status: Built.
Code: `crates/extensions/game-core/src/level_boot.rs`. Tests: its unit tests over a fake guest, and the ignored `level_boot::tests::every_disc_level_resolves`.
Switch: `H2_LEVEL`, `H2_DIFFICULTY` (unset), listed in [switches.md](../../runtime/switches.md).

`h2 play disc/halo2.iso --level 03a_oldmombasa [--difficulty heroic]`, or
`H2_LEVEL=03a_oldmombasa [H2_DIFFICULTY=heroic]` for `h2 run` (and `h2
play`), starts the requested campaign level without asking for a menu selection.
The difficulty is `easy`, `normal` (the default), `heroic` or `legendary`.

A rendered retail campaign opens screen `0xd1` on the main-menu map. In
`h2 play` this also applies to imported campaigns with level-select IDs.
The widget owns the loading clock, progress and transition.

Direct play keeps an active profile on controller one. Otherwise it loads
the controller's last saved profile, then the first saved profile in the
selected data directory, then the game's built-in Default. It creates no
profile.

The campaign player builder uses the signed-in profile's settings
and local identity so Start can open the pause menu. If enumeration or
sign-in fails, the log says why and the game starts with an unsigned
default player.

`h2 play --editor` uses the default player and routes Start to the editor.
[Loading screen](../../engine/native-render/ui/native-menus-overlay.md#the-loading-screen-in-rust).
Code: `crates/extensions/game-core/src/level_boot.rs`.

A level the disc does not list opens from its tags when `H2_MAP_DIR` holds
`<name>.map` or the tag store (`<data>/tags`) has a manifest for it
(`level_boot::tags_request`; ids unset, as for a level the globals do not name).

For a direct start, `level_boot::launch_levels` reads each cache header
in its bounded disc region. Studio reuses this list for the document
name, cache aliases and override filename. `resolve_from` validates the
selected tag index and looks up IDs in that map and the main menu. The
public `game.levels` list validates every candidate.

A lab start with a qualified Halo 3 disc stem such as `halo3/riverworld`
prepares that map with the active converter before launch. It skips
unrelated imports and leaves the whole-disc receipt alone. A later
`game.load` uses the installed content for the requested level.

### A name the disc and the store both have

A store level (`<data>/tags/<game>/levels/<stem>.toml`, from `h2 import
halo1` or `halo3`) can have the stem of a Halo 2 map: Halo 1's `beavercreek`
and Halo 2's Battle Canyon. The levels' map names differ (`halo1_beavercreek`, and `halo1_a30` for a campaign level,
`halo2` has none, [asset-store.md](../../games/h1/asset-store.md#map-names)),
but a bare `--level` name is a stem, a map name or a scenario basename, so
`level_boot::choose` resolves it:

| `--level` | Opens |
|---|---|
| `halo1/beavercreek`, `halo3/guardian`, `campaign-evolved/e10` | the level of that game's store folder (`halo1\beavercreek` and a `.map` suffix work too) |
| `halo2/beavercreek` | the disc's map |
| `--editor` with a disc filename | the disc map, even when an imported level shares its stem. Imported documents use names such as `halo3_zanzibar` |
| `beavercreek`, held by the disc and the store in a manual launch | an error naming `--level halo2/beavercreek` and `--level halo1/beavercreek`; nothing is picked |
| `bloodgulch`, held by one of them | that one, as before |

A qualified name the source lacks stops with the names its folder has.

The game opens a multiplayer store level by `maps\<game>_<stem>.map`
(`StoreLevel::map`), a name no Halo 2 map has, so the two levels share no
file name, cache entry or sandbox record. `SandboxLevels::stem_of` resolves
that name to the qualified stem `halo1/beavercreek` (`level_ref` reads that
game's entry, never a retail manifest), whose image id differs from the
retail map's. The bare `maps\beavercreek.map` stays the retail map.

The cache header keeps the bare name. At activation and snapshot restore,
`loaded_map::publish_file` selects the sandbox record using the active slot’s
source filename. This keeps the HUD, health, movement and tag formats tied
to the loaded image when two maps share that header name.

A multiplayer map from the disc (`--level ascension`, `H2_LEVEL=ascension`)
starts a local game instead: one player, the game's default Slayer
variant. `--difficulty` does not apply to it.

### A Map Pack map

`--level deltatap` (or `sanctuary`, the name the game shows) starts an
installed Map Pack map ([map-pack.md](../../formats/content/map-pack.md)),
which is not on the disc (`level_boot::map_pack_request`). Its request
carries what the menu's own start carries for the map's list slot, read
from the map's content package (`T:\$c\<offer ID>\patch.lvl`,
`map_select::map_of_package`):

| Option | Value | Why |
|---|---|---|
| map id | the record's (`patch.lvl +0x10c`) | the slot the content scan filled (`0x19be00`, [map-pack-playing.md](../../formats/content/map-pack-playing.md#81-where-10-reads-patchlvl)) |
| scenario path | the slot's path `t:\$C\<offer ID>\<map>` (slot `+0xb4c`) | `0x214db0` opens a `t:\` path as `<path>.map` and any other as `d:\maps\<basename>.map` |

The map header's own scenario path (`scenarios\multi\deltatap\deltatap`)
would make the game ask for `d:\maps\deltatap.map`, which the disc does not
have: the load fails and the game falls back to the main menu
(`level boot: mainmenu activated (mode 3), not the requested level`).
`H2_MAP_DIR` holding a play copy of the map (Studio's edits) keeps that
route instead. `maps.load` queues the same slot path
(`test_maps::request`).

### The main menu as a level

`--level mainmenu` (or `halo2/mainmenu`, `level_boot::names_main_menu`)
asks for the main menu itself. Studio starts it this way to preview the
menu's flythrough ([cinematics.md](../studio/cinematics.md#the-main-menu)).

| Step | What happens |
|---|---|
| Resolve | `level_boot::main_menu_request` reads `mainmenu.map`'s header from the disc (cache type 2, main menu) and takes its scenario path. A disc without it is refused |
| Install | no menu replacement: the game's own first `request_mainmenu` loads it, from the `H2_MAP_DIR` copy when there is one |
| Loaded mark | its activation (mode 3, its scenario) is the wanted game (`is_wanted`), so an `--editor-hold` game holds on the menu as on a level |

It has no variant, Forge or bots (each needs a multiplayer level), and the
run says `play: starting mainmenu main menu (...)`.

A film's game plays the same way: `level_boot::Request::recorded` takes the
options block the film holds (`film::start::GameStart::options`) and the
first map request queues it byte for byte, with no defaults built under it
(`steps_for`: write, then queue). The session kind byte (`+0x5`) is set to 1,
local, unless it is 0 (a campaign's), so a game that was played online loads
as a local one ([theater-design.md](../../live/theater-state/theater-design.md#playback)).

`H2_PERF_FROM=level` (with an `h2` built with `--features perf`) opens the
profiler session at the first present after the level loaded; with no
level requested it waits for the first game that is not the main menu.

## Campaign walkthrough

An editor-owned campaign game can run in [walkthrough mode](../../runtime/switches.md).
Mission scripts still run, including location triggers and checkpoints. The
game keeps AI actors from spawning or updating and leaves camera control with
the player when scripts call cinematic presentation functions. Script waits
still run, including waits for events that depend on AI. Scripted sounds and
object animations can still play.

## What a run says

```
play: starting 03a_oldmombasa heroic (scenarios\solo\03a_oldmombasa\03a_oldmombasa)
level boot: the game's options check passes
level boot: options queued
level boot: 03a_oldmombasa loaded at present N
perf: session from present N+1, the first after 03a_oldmombasa loaded
```

For a multiplayer map the word after the name is the variant name, with `slayer` as the default (`requesting
ascension slayer (scenario scenarios\multi\ascension\ascension, campaign
-1, map 80; ...)`). The options check line is the game's own validator
(`0x138180`) on what we built; if it says it rejects them they are queued
anyway, and the engine will most likely refuse them, so that line is the
first place to look when the level doesn't load.

The `play:` line is
`h2 play` only. A name the disc lacks stops before the build with the
disc's campaign and multiplayer map names, by kind, one per line. If the globals'
level list does not name the scenario, a `level boot:` line says so and the
campaign and map ids stay -1 (the options' own default).

A game that
activates with another scenario prints `level boot: <map> activated (mode
N), not the requested level`. The game falls back to the main menu when the
level's load fails, and the request is made once, so the run stays there;
when host data writes have failed (a full disk) the line says so with the count.

## How the game starts its first map

Static research in the retail XBE (`h2 disasm`). The main loop
(`0x12b450`) calls `request_mainmenu(0)` whenever the game state
(`0x4ed294`) is neither 2 nor 5 and no options are pending (`0x4ed39d`):
at boot that is the first map the game asks for. `request_mainmenu`
builds game options on its stack, clears and defaults them, writes mode 3
and the main menu's scenario path, adds one default local player and
queues them. The pending transition (`0x18e810`) then tears down, loads the
cache and activates the game.

The main menu's campaign start (CAMPAIGN, level, difficulty) is
`0x23643f`: it builds the same options with mode 1, the campaign and map
ids and difficulty from the menu's selection globals (`0x54e7c0`,
`0x54e7c4`, `0x54e7c8`), the scenario path from the level list
(`0x19c270`), players from the signed-in profiles (`0x23654b`), and queues
them through the same `0x18e790`.

The main-menu map owns the profile list. Its saved-file manager allocates
the index at `[0x51ea14]` (`0x2157e0` → `0x215880`) and fills it from disk
(`0x215790`). Before this, `0x215900` returns an empty list even with saves
on disk. A rendered retail campaign or a local-profile launch of an indexed
imported campaign enters the menu map before requesting the level.

At `0x1484df` the shell has built its root-screen request. The level boot writes the requested map, campaign and difficulty to the selection globals and selects loader `0x2b1467` on window 5, slot 4 for local player one. The loader opens screen `0xd1`.

Its init at `0x2c529c` passes the widget progress float to `0x28980`, its update at `0x2c552e` advances the float from the cache and UI clock, and its close tail calls `0x28950`. The widget reaches campaign start at `0x2c551b` once the cache and progress are ready. The direct launch signs in through the profile UI's calls (`editor_bots::profile::sign_in_campaign`) and fills its options' player records through the retail campaign player builder (`0x23654b`). The one-shot state and profile scratch space live beside the options in guest RAM.

The widget needs a signed-in local player. While the menu game (mode 3) has no player slot with bit 4 (`[0x54e8e0 + n*0xc70]`, counted by `0x18f911`), the network-screen sync (`0x199b08`, return `0x19b302`) calls `request_mainmenu(0)` and the root request puts press-start over the screen. When the widget opens before a profile is available, level boot sets the bit temporarily and clears it before the profile UI's sign-in.

The widget logs each step on target `level_boot`, all prefixed `widget:`: `armed` at install, one `shell root request at 0x1484df` line per root request (latch state, window, slot, loader), `opening the loading widget`, `campaign start reached` or `campaign start left to the menu` (latch and selected campaign and map), and `a loading screen closed` with the latch. A run that stays on the menu without `opening the loading widget` never had an armed latch at a root request; one that opened it and then shows `closed before the campaign start` lost the widget to another loading screen or screen request.

Headless, sim, lockstep, recorded and multiplayer launches queue options at
the first `request_mainmenu` call. So do campaigns without level-select IDs
and imported campaigns run without a local profile. Recordings keep their
own players. Other launches on this path use a default local player.

Subsequent menu requests use the regular shell. Both paths use the engine's cache slots, new-map callbacks and BSP activation.

`level-boot-menu` installs the first-request handler through the hook plan.
Frame timing observes the same map transition entry and measures both the
direct launch and regular menu requests.

### Multiplayer

A multiplayer game starts from the network session: `0x6ec80` (the only
other builder of options, besides the three above, that calls `0x138110`)
builds the options from the session state, for session types 0 to 2, and
starts the game directly (`0x18e8b0`, after the check
`0x138180`). For a session of type 0 (local) it writes:

- mode 2 at `+0`, `+4` = 1 and `+5` = 1 (the session kind; `OPTIONS_NEW`
  leaves `+5` at 0);
- campaign id, map id and path from the session (`+0x14`, `+0x18`,
  `+0x1c`);
- `+0x130` the variant's content index (-1 without one) and the `0x130`-byte
  game variant at `+0x134`;
- the player block (`+0x268`, `0x6c` bytes) and players (`+0x2d4`) from the
  session's.

`h2 play --variant NAME` (a stock game type: slayer, oddball, juggernaut,
king, ctf, assault, territories), `--time-limit SECS` and `--endless` (no
time limit and no score to win) build that variant
(`Request::set_stock_variant`) and reach the same boot variant as
`--game-variant FILE`; `--endless` alone leaves a campaign level as it is.

There is no session at boot, so the level boot fills those fields itself,
builds the variant with the game's own defaults for a game type
(`0x19d220`, game type 0, Slayer: what `0x1489b5` starts from before the
built-in's tag pairs), and adds the default players ([Local players](#local-players)) through
`0x138640`, which marks players differently for mode 2 and so runs after
the mode is written. Each default-player call keeps the options address
in ESI and passes it as the second stack argument, matching the retail
calls at `0x18f1a9` and `0x18f23d`. It is queued through `0x18e790` like the campaign
request, rather than started directly.

Studio can supply a portable variant record for an editor-mode
multiplayer launch ([switches.md](../../runtime/switches.md)). Level boot writes that
record in place of the default variant. A script carried by the file is
available in the run's script store.

The loaded mark wraps activation: after the original returns AL=1, the
game globals' active options name the scenario that loaded.

The same steps for a multiplayer map run from a game tick for the agent
API's `maps.test.load`, over an options block of the agent's
(`test_maps::game_steps`, [test-maps.md](../../tools/scenario-edit/test-maps.md)).

### Local players

`h2 play --level MAP --players N` (1 to 4) starts the level in split
screen with N local players and no menu. `level_boot::set_local_players`
holds the count for the run, and every options block the level boot
builds uses it: the default players call is `OPTIONS_PLAYERS(N, options)`
(`0x138640`), and a campaign writes `OPT_SPLIT` (`+0x12c`) as N > 1 and
`OPT_SINGLE` as its inverse. A rendered retail campaign's loading widget
seats the same default players in place of the signed-in profile's
(`loading_widget::start_campaign`). `game.load` builds its steps from the
same count (`level_boot::game_steps`).

Retail's options check (`OPTIONS_CHECK`, `0x138180`) passes a campaign
with one player, or two with `OPT_SPLIT`. Three or four fail it, and a
queued block of them loads the map and never starts ticking, so `h2 play`
refuses `--players` above 2 on a campaign level. Multiplayer takes 1 to 4.

The extra players need controllers the guest can open. The flag gives the
window a neutral pad on each of ports 1 to N - 1
(`AppConfig::neutral_pads`, [input.md](../../platform/input/input.md#neutral-pads)),
so `h2 agent input.pad` with `player` 1 to 3 drives them. Player one keeps
the keyboard and the first physical pad.

Frame cost by player count, for multiplayer and co-op:
[notes/2026-12-18-split-screen-perf.md](notes/2026-12-18-split-screen-perf.md).

### Incursion from Split Screen

Solo Split Screen uses the same guest and window. In
`crates/extensions/game-core/src/incursion_menu/local.rs`, Start checks the
controller, lobby and selected record again before the guest builds the
options. The game uses the disc's Coagulation path and IDs with the prepared
Incursion map. It writes the full Incursion variant, including Quick Options,
and queues local multiplayer with one player.

The queue ticket reserves game changes until the menu has released that
temporary map source. A refused start restores retired cache keys. After a
load the menu invalidates the temporary copy so the next Coagulation game
reads the stock map.

The Director attaches only after the resident map,
local player and variant pass validation. Its authority expires with the
map's edit epoch.

Solo System Link and Xbox Live use a separate offline launch. See
[Custom Games](../../extensions/game/party-lobby.md).

### Returning to the main menu

The guest's transition processes teardown, cache acquisition and map
activation before its first ordinary main-menu frame. The retail loading
loop can draw while the cache copy machine runs. A resident main-menu
cache can go through teardown and activation between ordinary presents.

On windowed runs, `game::return_to_menu` uses `OPTIONS_QUEUE` to ask
the host to show a black screen when a campaign or a
multiplayer map queues the menu. The display uses a prebuilt picture
through the [host shell](app.md). It can draw while the guest loads, and
holds the picture through activation, the first ordinary menu render
and the render worker's frames in flight.

In the browser the page's presenter shows the same black
(`web_runtime::services::draw::returning`), between the machine's steps and
over the frames the game makes until the hand-back.

The next successful guest
present takes over. A host pause here holds the picture until the
guest resumes presenting.

The host's picture leaves guest frame counts
to the actual frames. Exact films and lockstep runs
keep their original dispatch boundaries.

`h2 agent loads` measures the guest's transition, including file I/O,
render waits and genuine guest presents. For a split-screen check, leave
an active local match, then confirm that the black screen
replaces the dimmed match and that `h2 agent ui` (`H2_UI_WATCH=1`)
reports the menu after loading. The Mods list request and its answer run on Live workers. The
guest still owns variant tag publication and authoritative party
membership changes at their existing boundaries.

### Addresses

| Address | Name here | Use |
| --- | --- | --- |
| `0x0012b450` | main loop iteration | calls `request_mainmenu(0)` at `0x12b482` when no game runs and none is pending |
| `0x0018f1c0` | `REQUEST_MAINMENU` | `request_mainmenu(reason)`, stdcall, `ret 4`; builds and queues options directly for launches outside the loading widget |
| `0x00138110` | `OPTIONS_NEW` | clear the `0x1118`-byte options (ESI) and default them: mode 1, difficulty 1, ids -1, tick rate, seed |
| `0x00138640` | `OPTIONS_PLAYERS` | stdcall `(count, options)`, `ret 8`: `count` default local players (`+0x268`, `+0x2cc`, entries at `+0x2d4`, `0xe4` each) |
| `0x0018e790` | `OPTIONS_QUEUE` | copy options (EAX) to the pending block `0x4ed3a8`, set pending `0x4ed39d` |
| `0x001484df` | shell root screen request | selects the campaign loading widget for a direct indexed campaign |
| `0x0023643f` | menu campaign start | queues the requested campaign options when the direct launch widget finishes |
| `0x0023654b` | campaign player builder | fills the options' local player records from signed-in profiles |
| `0x0006ec80` | session game start | builds options from the network session for every multiplayer start, and a campaign's when the session holds a difficulty; asks `OPTIONS_CHECK` of what it built and gives up on the game when it answers false (`0x6f00c`); the multiplayer fields we write follow its local branch |
| `0x0019d220` | `VARIANT_DEFAULTS` | stdcall `(variant out, goof game type)`, `ret 8`: a default `0x130`-byte variant for the type (0 Slayer); code only, the name lookup is skipped while `0x4e034c` is null; `game.load` hides `matg` for the call when the running map's `matg +0x16c` tag has a null at data `+4` (a campaign map), which the lookup at `0x19d2d7` would read |
| `0x00138180` | `OPTIONS_CHECK` | stdcall `(options)`, `ret 4`: the game's options validator, AL=1 when valid; the level boot calls it and reports, the session start enforces it. For a campaign it wants exactly the listed players the co-op byte promises (`OPT_SPLIT`), one without it and two with it (`0x1383fb`); **hooked** (co-op over Live shows an armed session start's options the two it wants, [live-coop-join.md](../../live/coop/live-coop-join.md) 13.2) |
| `0x0018e8b0` | start game | what the session start calls directly; the queued request reaches it through the pending transition |
| `0x0019c270` | level lookup | `(campaign, map)` to the globals' level record |
| `0x0018f000` | `GAME_ACTIVATE` | activation, options in EAX, AL=1 on success; sets globals `+0x1120`; **hooked** (original, then the loaded mark) |
| `0x004e6948` | `GAME_GLOBALS` | game globals pointer: active options at `+8`, active byte at `+0x1120` |
| `0x004e034c` | globals tag pointer | `matg`; `+0x170` is the campaign level list `0x19c270` reads, `+0x178` the multiplayer one `0x19c5f0` reads |

| Options field | Offset | Written |
| --- | --- | --- |
| mode | `+0x0` | 1 campaign, 2 multiplayer (3 main menu) |
| session kind | `+0x5` (byte) | multiplayer: 1, local |
| campaign id | `+0x14` | campaign: from the level list, else -1; multiplayer: -1 |
| map id | `+0x18` | from the level list, else -1 |
| scenario path | `+0x1c`, `0x104` bytes | the cache header's scenario path |
| difficulty | `+0x12a` (word) | campaign: 0 easy, 1 normal, 2 heroic, 3 legendary |
| more than one player | `+0x12c` (byte) | campaign: 0 |
| its inverse | `+0x12d` (byte) | campaign: 1 |
| variant content index | `+0x130` | multiplayer: -1 |
| game variant | `+0x134`, `0x130` bytes | multiplayer: built by `0x19d220` |

The campaign and map ids are read at launch from the level's own `matg`
(else `mainmenu.map`'s): block `+0x170`, element 0, whose first field is a
`(count, address)` block of `0x108`-byte levels: `+0` campaign id, `+4`
map id, `+8` scenario path. A multiplayer map's id comes from block
`+0x178`, element 0, the `(count, address)` block at `+0x10` of
`0xc64`-byte levels: `+0` map id, `+0xb4c` scenario path (Ascension is
80). The level names on the disc are the campaign and multiplayer maps'
file names (`h2 maps` lists them; cache types Campaign and Multiplayer).

Our guest memory: `0xa2f40000` (the activation original's alias, RX) and
`0xa2f41000` (the options we build, `0x2000` RW).

## Not verified

Proved by tests over a fake guest (the options fields, the globals read,
the level match, the perf trigger, the level-list read, the name lookup)
and the CLI parsing tests. The loading-widget tests cover the first root request, selection globals, profile selection and player identity, clock and one-shot state. A rendered direct launch through widget teardown and first gameplay frame needs a game run.

For multiplayer the open questions are whether a game without a network
session runs (local games normally have one), and whether the code-only
Slayer variant (no tag pairs, no name) is accepted; the options check line
answers the second before the load.

The level-list layout at `matg +0x170` is read from the code of `0x19c270`
and checked against the retail disc by the ignored test
`level_boot::tests::every_disc_level_resolves` (every campaign map
resolves to campaign 1 and a map id, every multiplayer map to a map id; `H2_DISC=... cargo test -p boot --lib
level_boot -- --ignored --nocapture`). Resolving reads the disc's map
headers at launch, about a second.
